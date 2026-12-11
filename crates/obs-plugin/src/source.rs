//! 参加者1人ぶんのソース。黙っている時・喋っている時の絵を切り替え、喋っている間は動かす。
//!
//! 画像の読み込み（ファイル・アイコンの取得）は別スレッドで行い、
//! 絵（テクスチャ）は描画スレッドの video_render の中で作る。

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::anim::{Animator, Frame};
use crate::config::{effect_color_linear, emphasis_width, glow_gain, intensity_scale, DisplaySettings, Effect, ImageMode, NameMode};
use crate::ffi::{self, gs_effect_t, gs_texture_t, obs_data_t, obs_properties_t, obs_source_t};
use crate::images::{self, Rgba};
use crate::layout;
use crate::outline::{self, DistField, PAD};
use crate::plugin::{cstr_to_string, guard, lock, log_warn, plugin};

pub const SOURCE_ID: &CStr = c"discord_voice_member";

// 設定の項目名
pub const K_USER_ID: &CStr = c"user_id";
pub const K_DISPLAY_NAME: &CStr = c"display_name";
pub const K_AVATAR_URL: &CStr = c"avatar_url";
pub const K_IMAGE_MODE: &CStr = c"image_mode";
pub const K_IMG_SILENT: &CStr = c"img_silent";
pub const K_IMG_TALK: &CStr = c"img_talk";

/// 縁取り・光る用のシェーダー（OBS の .effect 書式）。
/// image は余白なしの絵、dist は余白つきの距離場（R8。値×63.75 が画素単位の距離）。
/// color は線形の色に不透明度を掛けたもの（premultiplied）。
const EMPHASIS_EFFECT: &str = r#"
uniform float4x4 ViewProj;
uniform texture2d image;
uniform texture2d dist;
uniform float4 color;
uniform float2 img_size;
uniform float pad;
uniform float width;
uniform int mode;
uniform float strength;
uniform float gain;
uniform float time;

sampler_state def_sampler {
	Filter   = Linear;
	AddressU = Clamp;
	AddressV = Clamp;
};

struct VertInOut {
	float4 pos : POSITION;
	float2 uv  : TEXCOORD0;
};

VertInOut VSDefault(VertInOut vert_in)
{
	VertInOut vert_out;
	vert_out.pos = mul(float4(vert_in.pos.xyz, 1.0), ViewProj);
	vert_out.uv  = vert_in.uv;
	return vert_out;
}

float4 PSEmphasis(VertInOut vert_in) : TARGET
{
	float2 full = img_size + float2(pad * 2.0, pad * 2.0);
	float2 uvi = (vert_in.uv * full - float2(pad, pad)) / img_size;
	float4 img = image.Sample(def_sampler, clamp(uvi, float2(0.0, 0.0), float2(1.0, 1.0)));
	float inside = (uvi.x >= 0.0 && uvi.x <= 1.0 && uvi.y >= 0.0 && uvi.y <= 1.0) ? 1.0 : 0.0;
	img = img * inside;

	float d = dist.Sample(def_sampler, vert_in.uv).r * 63.75;
	float a = 0.0;
	if (mode == 1) {
		a = 1.0 - smoothstep(width - 0.75, width + 0.75, d);
	} else if (mode == 2) {
		float g = saturate(1.0 - d / (width * 1.6));
		a = saturate(g * g * (0.75 + 0.25 * sin(time * 6.0)) * gain);
	}
	float4 c = color * (a * strength);
	return img + c * (1.0 - img.a);
}

technique Draw
{
	pass
	{
		vertex_shader = VSDefault(vert_in);
		pixel_shader  = PSEmphasis(vert_in);
	}
}
"#;

enum EffectState {
    Unset,
    Failed,
    Ready(usize),
}

static EFFECT: Mutex<EffectState> = Mutex::new(EffectState::Unset);

/// 縁取り用シェーダー。最初に呼ばれた時に1回だけ作る（描画スレッド＝グラフィックスの中で呼ぶこと）。
/// 作れなかった時は null を返し、呼び出し側は既定の描画にする。
unsafe fn emphasis_effect() -> *mut gs_effect_t {
    let mut st = lock(&EFFECT);
    match *st {
        EffectState::Ready(p) => return p as *mut gs_effect_t,
        EffectState::Failed => return std::ptr::null_mut(),
        EffectState::Unset => {}
    }
    let src = std::ffi::CString::new(EMPHASIS_EFFECT).unwrap_or_default();
    let mut err: *mut c_char = std::ptr::null_mut();
    let e = ffi::gs_effect_create(src.as_ptr(), c"discord_voice_emphasis".as_ptr(), &mut err);
    if e.is_null() {
        let msg = if err.is_null() { "原因は分かりません".to_string() } else { cstr_to_string(err) };
        if !err.is_null() {
            ffi::bfree(err as *mut c_void);
        }
        log_warn(&format!("縁取り用の描画設定を作れませんでした（縁取りなしで表示します）: {msg}"));
        *st = EffectState::Failed;
        return std::ptr::null_mut();
    }
    if !err.is_null() {
        ffi::bfree(err as *mut c_void);
    }
    *st = EffectState::Ready(e as usize);
    e
}

/// モジュール解放時の後始末（obs_module_unload から）
pub unsafe fn destroy_effect() {
    let old = std::mem::replace(&mut *lock(&EFFECT), EffectState::Unset);
    if let EffectState::Ready(p) = old {
        ffi::obs_enter_graphics();
        ffi::gs_effect_destroy(p as *mut gs_effect_t);
        ffi::obs_leave_graphics();
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Spec {
    Avatar(String),
    Files([String; 2]),
}

struct Tex {
    ptr: *mut gs_texture_t,
    /// 距離場（GS_R8）。作れなかった時は null
    dist: *mut gs_texture_t,
    w: u32,
    h: u32,
}

/// 名前の絵（余白と縁取りを含む。アルファ乗算済み RGBA）
struct NameTex {
    ptr: *mut gs_texture_t,
    w: u32,
    h: u32,
}

/// 名前の絵を作る依頼の中身（画面スレッドで文字を絵にして pending に入れる）
struct NameJob {
    key: NameKey,
    pending: Arc<Mutex<Option<(NameKey, Rgba)>>>,
}

/// 名前の絵を作り直す条件（文字・文字の大きさ・最大の幅）
#[derive(Clone, PartialEq, Debug)]
struct NameKey {
    text: String,
    font_px: u32,
    max_w: u32,
    color: String,
    outline_color: String,
    outline: u32,
}

unsafe extern "C" fn render_name_task(param: *mut c_void) {
    guard("render_name_task", || {
        let job = Box::from_raw(param as *mut NameJob);
        if let Some((data, w, h)) = crate::dock::render_name(&job.key.text, job.key.font_px, job.key.max_w, &job.key.color, &job.key.outline_color, job.key.outline) {
            *lock(&job.pending) = Some((job.key.clone(), Rgba { width: w, height: h, data }));
        }
    });
}

type Loaded = [Option<(Rgba, DistField)>; 2];

struct State {
    user_id: String,
    anim: Animator,
    /// この人に使う表示の設定（モード・個別の上書きを見て video_tick のたびに読み直す）
    display: DisplaySettings,
    spec: Option<Spec>,
    /// 0: 黙っている時 1: 喋っている時
    tex: [Option<Tex>; 2],
    size: (u32, u32),
    /// 設定に入っていた表示名（参加者の一覧に見つからない時の予備）
    fallback_name: String,
    /// いまの表示名（video_tick で参加者の一覧から読み直す）
    name: String,
    name_tex: Option<NameTex>,
    /// 作る依頼を出した（または作れた）名前の絵の条件
    name_key: Option<NameKey>,
}

struct MemberSource {
    state: Mutex<State>,
    name_pending: Arc<Mutex<Option<(NameKey, Rgba)>>>,
    pending: Arc<Mutex<Option<Loaded>>>,
    generation: Arc<AtomicU64>,
}

pub unsafe fn get_str(data: *mut obs_data_t, key: &CStr) -> String {
    cstr_to_string(ffi::obs_data_get_string(data, key.as_ptr()))
}

fn with_dist(img: Rgba) -> Option<(Rgba, DistField)> {
    let d = outline::distance_field(&img.data, img.width, img.height);
    Some((img, d))
}

unsafe fn destroy_tex(t: &Tex) {
    ffi::gs_texture_destroy(t.ptr);
    if !t.dist.is_null() {
        ffi::gs_texture_destroy(t.dist);
    }
}

unsafe fn self_ref<'a>(data: *mut c_void) -> &'a MemberSource {
    &*(data as *const MemberSource)
}

impl MemberSource {
    fn start_load(&self, spec: Spec) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let generation = self.generation.clone();
        let pending = self.pending.clone();
        std::thread::spawn(move || {
            let loaded: Loaded = match &spec {
                Spec::Avatar(url) if url.is_empty() => [None, None],
                Spec::Avatar(url) => match images::fetch_avatar(url) {
                    Ok(img) => [with_dist(img), None],
                    Err(e) => {
                        log_warn(&e);
                        [None, None]
                    }
                },
                Spec::Files(paths) => {
                    let load = |p: &String| {
                        if p.is_empty() {
                            return None;
                        }
                        images::load_file(p).map_err(|e| log_warn(&e)).ok().and_then(with_dist)
                    };
                    [load(&paths[0]), load(&paths[1])]
                }
            };
            if generation.load(Ordering::SeqCst) == gen {
                *lock(&pending) = Some(loaded);
            }
        });
    }

    unsafe fn apply_settings(&self, settings: *mut obs_data_t) -> (String, ImageMode, [String; 2]) {
        let user_id = get_str(settings, K_USER_ID);
        let mode = ImageMode::parse(&get_str(settings, K_IMAGE_MODE));
        let files = [get_str(settings, K_IMG_SILENT), get_str(settings, K_IMG_TALK)];
        let spec = match mode {
            ImageMode::Avatar => Spec::Avatar(get_str(settings, K_AVATAR_URL)),
            ImageMode::Files => Spec::Files(files.clone()),
        };
        let reload = {
            let mut st = lock(&self.state);
            st.user_id = user_id.clone();
            st.fallback_name = get_str(settings, K_DISPLAY_NAME);
            if st.spec.as_ref() != Some(&spec) {
                st.spec = Some(spec.clone());
                true
            } else {
                false
            }
        };
        if reload {
            self.start_load(spec);
        }
        (user_id, mode, files)
    }
}

// ---- OBSから呼ばれる関数 ----

unsafe extern "C" fn get_name(_type_data: *mut c_void) -> *const c_char {
    c"Discordボイス参加者（自動）".as_ptr()
}

unsafe extern "C" fn create(settings: *mut obs_data_t, _source: *mut obs_source_t) -> *mut c_void {
    guard("create", || {
        let ms = Box::new(MemberSource {
            state: Mutex::new(State {
                user_id: String::new(),
                anim: Animator::new(),
                display: DisplaySettings::default(),
                spec: None,
                tex: [None, None],
                size: (0, 0),
                fallback_name: String::new(),
                name: String::new(),
                name_tex: None,
                name_key: None,
            }),
            name_pending: Arc::new(Mutex::new(None)),
            pending: Arc::new(Mutex::new(None)),
            generation: Arc::new(AtomicU64::new(0)),
        });
        ms.apply_settings(settings);
        Box::into_raw(ms) as *mut c_void
    })
    .unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn destroy(data: *mut c_void) {
    guard("destroy", || {
        let ms = Box::from_raw(data as *mut MemberSource);
        ms.generation.fetch_add(1, Ordering::SeqCst); // 読み込み途中のものを捨てる
        let texes: Vec<Tex> = lock(&ms.state).tex.iter_mut().filter_map(Option::take).collect();
        let name_tex = lock(&ms.state).name_tex.take();
        if !texes.is_empty() || name_tex.is_some() {
            ffi::obs_enter_graphics();
            for t in &texes {
                destroy_tex(t);
            }
            if let Some(n) = &name_tex {
                ffi::gs_texture_destroy(n.ptr);
            }
            ffi::obs_leave_graphics();
        }
    });
}

unsafe extern "C" fn get_width(data: *mut c_void) -> u32 {
    lock(&self_ref(data).state).size.0
}

unsafe extern "C" fn get_height(data: *mut c_void) -> u32 {
    lock(&self_ref(data).state).size.1
}

unsafe extern "C" fn get_defaults(settings: *mut obs_data_t) {
    ffi::obs_data_set_default_string(settings, K_IMAGE_MODE.as_ptr(), c"avatar".as_ptr());
}

unsafe extern "C" fn get_properties(_data: *mut c_void) -> *mut obs_properties_t {
    let props = ffi::obs_properties_create();
    ffi::obs_properties_add_text(
        props,
        c"info".as_ptr(),
        c"このソースはDiscordのVC参加者に合わせて自動で追加・削除されます。画像の設定はユーザーIDごとに保存され、次に参加した時も使われます。喋った時の強調や動きは、ドック「Discordボイスオーバーレイ」の「表示の設定」で変えます。".as_ptr(),
        ffi::OBS_TEXT_INFO,
    );
    let mode = ffi::obs_properties_add_list(props, K_IMAGE_MODE.as_ptr(), c"画像の種類".as_ptr(), ffi::OBS_COMBO_TYPE_LIST, ffi::OBS_COMBO_FORMAT_STRING);
    ffi::obs_property_list_add_string(mode, c"Discordアイコン".as_ptr(), c"avatar".as_ptr());
    ffi::obs_property_list_add_string(mode, c"画像ファイル".as_ptr(), c"files".as_ptr());

    let filter = c"画像 (*.png *.jpg *.jpeg *.gif *.webp *.bmp);;すべてのファイル (*.*)".as_ptr();
    ffi::obs_properties_add_path(props, K_IMG_SILENT.as_ptr(), c"黙っている時の画像".as_ptr(), ffi::OBS_PATH_FILE, filter, std::ptr::null());
    ffi::obs_properties_add_path(props, K_IMG_TALK.as_ptr(), c"喋っている時の画像（なくても大丈夫です）".as_ptr(), ffi::OBS_PATH_FILE, filter, std::ptr::null());

    props
}

/// プロパティ画面で変えられた時。ユーザーIDごとの設定にも書き戻す
unsafe extern "C" fn update(data: *mut c_void, settings: *mut obs_data_t) {
    guard("update", || {
        let (user_id, mode, files) = self_ref(data).apply_settings(settings);
        if user_id.is_empty() {
            return;
        }
        let p = plugin();
        {
            let mut cfg = lock(&p.config);
            let m = cfg.members.entry(user_id).or_default();
            m.image_mode = mode;
            let [s, t] = files;
            m.img_silent = s;
            m.img_talk = t;
        }
        p.save_config();
    });
}

unsafe extern "C" fn video_tick(data: *mut c_void, seconds: f32) {
    guard("video_tick", || {
        let ms = self_ref(data);
        let uid = lock(&ms.state).user_id.clone();
        // 表示名は参加者の一覧から読む（Discord側で名前が変わるとここに出る）
        let live_name = lock(&plugin().manager).members.iter().find(|m| m.user_id == uid).map(|m| m.display_name.clone());
        let mut st = lock(&ms.state);
        st.name = live_name.unwrap_or_else(|| st.fallback_name.clone());
        let talking = lock(&plugin().talking).get(&st.user_id).copied().unwrap_or(false);
        // モードと上書きを見て、この人に使う設定を引く（config のロックは設定の複製だけの短い間）
        let display = lock(&plugin().config).effective_display(&st.user_id).clone();
        st.display = display;
        st.anim.set_talking(talking);
        st.anim.tick(seconds);
    });
}

unsafe extern "C" fn video_render(data: *mut c_void, _effect: *mut gs_effect_t) {
    guard("video_render", || {
        let ms = self_ref(data);
        let mut st = lock(&ms.state);

        // 読み込みが済んだ画像を絵にする（ここは描画スレッドなので、そのまま作れる）
        if let Some(loaded) = lock(&ms.pending).take() {
            for (slot, img) in st.tex.iter_mut().zip(loaded.iter()) {
                if let Some(old) = slot.take() {
                    destroy_tex(&old);
                }
                if let Some((img, df)) = img {
                    let ptr = img.data.as_ptr();
                    let t = ffi::gs_texture_create(img.width, img.height, ffi::GS_RGBA, 1, &ptr, 0);
                    if !t.is_null() {
                        let dp = df.data.as_ptr();
                        let dist = ffi::gs_texture_create(df.width, df.height, ffi::GS_R8, 1, &dp, 0);
                        *slot = Some(Tex { ptr: t, dist, w: img.width, h: img.height });
                    }
                }
            }
            let new_size = st.tex.iter().flatten().next().map(|t| (t.w, t.h)).unwrap_or((0, 0));
            let changed = new_size != st.size;
            st.size = new_size;
            if changed && new_size != (0, 0) {
                // 大きさが分かった・変わったので、画面内に収まっているか画面スレッドで調べてもらう
                ffi::obs_queue_task(ffi::OBS_TASK_UI, crate::manager::check_layout, std::ptr::null_mut(), false);
            }
        }

        update_name(ms, &mut st);

        let pick = |i: usize| st.tex[i].as_ref();
        let tex = match st.anim.frame() {
            Frame::Silent => pick(0).or(pick(1)),
            Frame::Talking => pick(1).or(pick(0)),
        };
        let Some(tex) = tex else { return };
        let (w, h) = (st.size.0 as f32, st.size.1 as f32);
        let amp = st.anim.amp();
        let t = st.anim.time;

        ffi::gs_matrix_push();
        let k = intensity_scale(st.display.intensity);
        if amp > 0.0 {
            match st.display.effect {
                // 強度は振れ幅・拡大量に比例（既定が従来の量）
                Effect::None | Effect::Outline | Effect::Glow => {}
                Effect::Bounce => ffi::gs_matrix_translate3f(0.0, -(t * 12.0).sin().abs() * h * 0.06 * k * amp, 0.0),
                Effect::Shake => {
                    // 足元を軸に左右へ揺らす
                    ffi::gs_matrix_translate3f(w / 2.0, h, 0.0);
                    ffi::gs_matrix_rotaa4f(0.0, 0.0, 1.0, (t * 14.0).sin() * 0.06 * k * amp);
                    ffi::gs_matrix_translate3f(-w / 2.0, -h, 0.0);
                }
                Effect::Pop => {
                    let s = 1.0 + 0.08 * k * amp;
                    ffi::gs_matrix_translate3f(w / 2.0, h / 2.0, 0.0);
                    ffi::gs_matrix_scale3f(s, s, 1.0);
                    ffi::gs_matrix_translate3f(-w / 2.0, -h / 2.0, 0.0);
                }
            }
        }

        // 左右反転: ソースの枠の中心（x = w/2）で x を反転する。動きの後に掛けるので、動き・縁取り・光るは反転後の絵にそのまま掛かる
        if st.display.flip_h {
            ffi::gs_matrix_translate3f(w / 2.0, 0.0, 0.0);
            ffi::gs_matrix_scale3f(-1.0, 1.0, 1.0);
            ffi::gs_matrix_translate3f(-w / 2.0, 0.0, 0.0);
        }

        let previous = ffi::gs_framebuffer_srgb_enabled();
        ffi::gs_enable_framebuffer_srgb(true);
        ffi::gs_blend_state_push();
        ffi::gs_blend_function(ffi::GS_BLEND_ONE, ffi::GS_BLEND_INVSRCALPHA);
        let custom = if st.display.effect.is_emphasis() && amp > 0.001 && !tex.dist.is_null() { emphasis_effect() } else { std::ptr::null_mut() };
        if !custom.is_null() {
            let prm = |n: &CStr| ffi::gs_effect_get_param_by_name(custom, n.as_ptr());
            ffi::gs_effect_set_texture_srgb(prm(c"image"), tex.ptr);
            ffi::gs_effect_set_texture(prm(c"dist"), tex.dist);
            let [cr, cg, cb] = effect_color_linear(&st.display.effect_color);
            ffi::gs_effect_set_vec4(prm(c"color"), &ffi::Vec4 { x: cr, y: cg, z: cb, w: 1.0 });
            ffi::gs_effect_set_vec2(prm(c"img_size"), &ffi::Vec2 { x: tex.w as f32, y: tex.h as f32 });
            ffi::gs_effect_set_float(prm(c"pad"), PAD as f32);
            ffi::gs_effect_set_float(prm(c"width"), emphasis_width(st.display.intensity));
            ffi::gs_effect_set_int(prm(c"mode"), if st.display.effect == Effect::Glow { 2 } else { 1 });
            ffi::gs_effect_set_float(prm(c"strength"), amp.clamp(0.0, 1.0));
            ffi::gs_effect_set_float(prm(c"gain"), if st.display.effect == Effect::Glow { glow_gain(st.display.intensity) } else { 1.0 });
            ffi::gs_effect_set_float(prm(c"time"), t);
            // 余白ぶん左上へずらし、余白込みの四角を描く（ソースの大きさは元の絵のまま）
            ffi::gs_matrix_translate3f(-(PAD as f32), -(PAD as f32), 0.0);
            while ffi::gs_effect_loop(custom, c"Draw".as_ptr()) {
                ffi::gs_draw_sprite(std::ptr::null_mut(), 0, tex.w + 2 * PAD, tex.h + 2 * PAD);
            }
        } else {
            // OBS_SOURCE_CUSTOM_DRAW のため effect は渡されない。既定エフェクトを自分で回して描く
            let base = ffi::obs_get_base_effect(ffi::OBS_EFFECT_DEFAULT);
            if !base.is_null() {
                let param = ffi::gs_effect_get_param_by_name(base, c"image".as_ptr());
                ffi::gs_effect_set_texture_srgb(param, tex.ptr);
                while ffi::gs_effect_loop(base, c"Draw".as_ptr()) {
                    ffi::gs_draw_sprite(tex.ptr, 0, st.size.0, st.size.1);
                }
            }
        }
        ffi::gs_blend_state_pop();
        ffi::gs_enable_framebuffer_srgb(previous);
        ffi::gs_matrix_pop();
        // 名前は動き・縁取り・光るの影響を受けないよう、最後に別に描く
        draw_name(&st);
    });
}

/// 名前の絵の作り直し（必要なら画面スレッドへ依頼）と、できた絵の取り込み。描画スレッドで呼ぶ
unsafe fn update_name(ms: &MemberSource, st: &mut State) {
    let d = st.display.clone();
    let want = d.name_mode != NameMode::None && !st.name.trim().is_empty() && st.size.0 > 0;
    if !want {
        if let Some(n) = st.name_tex.take() {
            ffi::gs_texture_destroy(n.ptr);
        }
        st.name_key = None;
        lock(&ms.name_pending).take();
        return;
    }
    let key = NameKey { text: st.name.clone(), font_px: layout::name_font_px(st.size.0, d.name_size), max_w: layout::name_max_width(st.size.0, d.name_mode), color: d.name_color.clone(), outline_color: d.name_outline_color.clone(), outline: d.name_outline.max(0) as u32 };
    // できた絵を取り込む（古い条件のものは捨てる）
    if let Some((k, img)) = lock(&ms.name_pending).take() {
        if Some(&k) == st.name_key.as_ref() {
            let ptr = img.data.as_ptr();
            let t = ffi::gs_texture_create(img.width, img.height, ffi::GS_RGBA, 1, &ptr, 0);
            if !t.is_null() {
                if let Some(old) = st.name_tex.replace(NameTex { ptr: t, w: img.width, h: img.height }) {
                    ffi::gs_texture_destroy(old.ptr);
                }
            }
        }
    }
    if st.name_key.as_ref() != Some(&key) {
        st.name_key = Some(key.clone());
        let job = Box::new(NameJob { key, pending: ms.name_pending.clone() });
        ffi::obs_queue_task(ffi::OBS_TASK_UI, render_name_task, Box::into_raw(job) as *mut c_void, false);
    }
}

/// 名前を絵の位置を基準に描く（ソースの大きさは変えず、はみ出す分はそのまま描く）
unsafe fn draw_name(st: &State) {
    let Some(n) = st.name_tex.as_ref() else { return };
    let d = st.display.clone();
    let Some((x, y)) = layout::name_origin(
        d.name_mode,
        d.name_align,
        st.size.0 as f32,
        st.size.1 as f32,
        n.w as f32,
        n.h as f32,
        d.name_gap as f32,
        d.name_dx as f32,
        d.name_dy as f32,
    ) else {
        return;
    };
    let base = ffi::obs_get_base_effect(ffi::OBS_EFFECT_DEFAULT);
    if base.is_null() {
        return;
    }
    let previous = ffi::gs_framebuffer_srgb_enabled();
    ffi::gs_enable_framebuffer_srgb(true);
    ffi::gs_blend_state_push();
    ffi::gs_blend_function(ffi::GS_BLEND_ONE, ffi::GS_BLEND_INVSRCALPHA);
    ffi::gs_matrix_push();
    ffi::gs_matrix_translate3f(x.round(), y.round(), 0.0);
    let param = ffi::gs_effect_get_param_by_name(base, c"image".as_ptr());
    ffi::gs_effect_set_texture_srgb(param, n.ptr);
    while ffi::gs_effect_loop(base, c"Draw".as_ptr()) {
        ffi::gs_draw_sprite(n.ptr, 0, n.w, n.h);
    }
    ffi::gs_matrix_pop();
    ffi::gs_blend_state_pop();
    ffi::gs_enable_framebuffer_srgb(previous);
}

pub unsafe fn register() {
    let info = ffi::ObsSourceInfo {
        id: SOURCE_ID.as_ptr(),
        type_: ffi::OBS_SOURCE_TYPE_INPUT,
        output_flags: ffi::OBS_SOURCE_VIDEO | ffi::OBS_SOURCE_CUSTOM_DRAW | ffi::OBS_SOURCE_SRGB | ffi::OBS_SOURCE_DO_NOT_DUPLICATE,
        get_name: Some(get_name),
        create: Some(create),
        destroy: Some(destroy),
        get_width: Some(get_width),
        get_height: Some(get_height),
        get_defaults: Some(get_defaults),
        get_properties: Some(get_properties),
        update: Some(update),
        activate: None,
        deactivate: None,
        show: None,
        hide: None,
        video_tick: Some(video_tick),
        video_render: Some(video_render),
    };
    ffi::obs_register_source_s(&info, std::mem::size_of::<ffi::ObsSourceInfo>());
}
