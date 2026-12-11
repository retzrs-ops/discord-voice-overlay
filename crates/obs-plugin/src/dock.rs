//! 設定ドック（C++/Qt、`cpp/dock.cpp`）とのつなぎ。
//!
//! 画面の部品は C++ だけで作り、中身の処理（状態・保存・つなぎ直し・シーン切り替え）はこのファイルの
//! `dvo_*` 関数（C の関数）として Rust に置く。これらはすべて OBS の画面スレッド（Qt のメインスレッド）から呼ばれる。
//! Qt が無い環境で作った時（`dvo_dock` が無効）は、ドックを足さずにログだけ出す。

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use discord_voice::{CredentialStore, Credentials};
use serde_json::json;

use crate::config::{Effect, IconSize, ImageMode, NameAlign, NameMode, MAX_INTENSITY, MAX_NAME_GAP, MAX_NAME_OFFSET, MAX_NAME_SIZE, MIN_INTENSITY, MIN_NAME_SIZE};
use crate::ffi;
use crate::images::{self, Rgba};
use crate::manager;
use crate::plugin::{cstr_to_string, guard, lock, log_info, log_warn, plugin, start_discord};

#[cfg(dvo_dock)]
extern "C" {
    /// C++ 側。QWidget* を返す
    fn dvo_dock_create() -> *mut c_void;
    /// C++ 側。名前を縁取りつきの RGBA（アルファ乗算済み）にする。返す領域は次の呼び出しまで有効
    fn dvo_render_name(utf8: *const c_char, font_px: c_int, max_w: c_int, color: *const c_char, outline_color: *const c_char, outline: c_int, w: *mut c_int, h: *mut c_int) -> *const u8;
}

/// 名前を絵（RGBA・アルファ乗算済み）にする。画面スレッドから呼ぶこと。作れなければ None
pub fn render_name(text: &str, font_px: u32, max_w: u32, color: &str, outline_color: &str, outline: u32) -> Option<(Vec<u8>, u32, u32)> {
    #[cfg(dvo_dock)]
    unsafe {
        let c = CString::new(text.replace('\0', "")).ok()?;
        let col = CString::new(color).ok()?;
        let oc = CString::new(outline_color).ok()?;
        let (mut w, mut h): (c_int, c_int) = (0, 0);
        let p = dvo_render_name(c.as_ptr(), font_px as c_int, max_w as c_int, col.as_ptr(), oc.as_ptr(), outline as c_int, &mut w, &mut h);
        if p.is_null() || w <= 0 || h <= 0 {
            return None;
        }
        Some((std::slice::from_raw_parts(p, (w as usize) * (h as usize) * 4).to_vec(), w as u32, h as u32))
    }
    #[cfg(not(dvo_dock))]
    {
        let _ = (text, font_px, max_w, color, outline_color, outline);
        None
    }
}

const DOCK_ID: &CStr = c"discord-voice-overlay-dock";
const DOCK_TITLE: &CStr = c"Discordボイスオーバーレイ";

pub fn add_dock() {
    #[cfg(dvo_dock)]
    unsafe {
        let w = dvo_dock_create();
        if w.is_null() || !ffi::obs_frontend_add_dock_by_id(DOCK_ID.as_ptr(), DOCK_TITLE.as_ptr(), w) {
            log_warn("設定ドックを追加できませんでした");
        } else {
            log_info("設定ドックを追加しました（表示メニューの「ドック」から出し入れできます）");
        }
    }
    #[cfg(not(dvo_dock))]
    {
        let _ = (DOCK_ID, DOCK_TITLE);
        log_warn("設定ドックなしで作られた版です（Qt が無い環境でビルドされました）");
    }
}

// ---- C++ に返す文字列・画像の置き場（返した後も次の呼び出しまで有効）----

static SNAPSHOT: Mutex<Option<CString>> = Mutex::new(None);
static MESSAGE: Mutex<Option<CString>> = Mutex::new(None);
static AVATAR_BUF: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn keep(slot: &Mutex<Option<CString>>, s: &str) -> *const c_char {
    let c = CString::new(s.replace('\0', "")).unwrap_or_default();
    let mut g = lock(slot);
    *g = Some(c);
    g.as_ref().map(|c| c.as_ptr()).unwrap_or(c"".as_ptr())
}

// ---- アイコン（裏のスレッドで取ってくる）----

enum Avatar {
    Loading,
    Failed,
    Ready(Rgba),
}

static AVATARS: Mutex<Option<HashMap<String, Avatar>>> = Mutex::new(None);

/// アイコンの置き場に残す数の上限
const AVATAR_CACHE_MAX: usize = 64;

/// いま置き場にあるアイコンの数（使用状況のログ用）
pub fn avatar_cache_len() -> usize {
    lock(&AVATARS).as_ref().map_or(0, |m| m.len())
}

// ---- シーン一覧 ----

unsafe extern "C" fn collect_scene_name(param: *mut c_void, scene_src: *mut ffi::obs_source_t) -> bool {
    let out = &mut *(param as *mut Vec<String>);
    out.push(cstr_to_string(ffi::obs_source_get_name(scene_src)));
    true
}

fn scene_names() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    unsafe { ffi::obs_enum_scenes(collect_scene_name, &mut names as *mut _ as *mut c_void) };
    names.sort();
    names
}

// ---- C++ から呼ばれる関数 ----

fn display_json(d: &crate::config::DisplaySettings) -> serde_json::Value {
    json!({
        "effect": d.effect.as_str(),
        "intensity": d.intensity,
        "effect_color": d.effect_color,
        "icon_size": d.icon_size.as_str(),
        "flip_h": d.flip_h,
        "name_mode": d.name_mode.as_str(),
        "name_size": d.name_size,
        "name_align": d.name_align.as_str(),
        "name_color": d.name_color,
        "name_outline_color": d.name_outline_color,
        "name_outline": d.name_outline,
        "name_gap": d.name_gap,
        "name_dx": d.name_dx,
        "name_dy": d.name_dy,
    })
}

/// C++ から来た「編集する人」。空なら共通設定
unsafe fn target_user(user_id: *const c_char) -> Option<String> {
    let id = cstr_to_string(user_id);
    if id.is_empty() { None } else { Some(id) }
}

/// ドックに見せる、いまの全部の様子（JSON）
#[no_mangle]
pub extern "C" fn dvo_snapshot_json() -> *const c_char {
    guard("dvo_snapshot_json", || {
        let p = plugin();
        let configured = p.configured.load(Ordering::SeqCst);
        let status = if configured {
            lock(&p.status).clone()
        } else {
            "最初の設定がまだです。下の手順にそって、設定してください".to_string()
        };
        let talking = lock(&p.talking).clone();
        let mgr_members = lock(&p.manager).members.clone();
        let members: Vec<_> = {
            let cfg = lock(&p.config);
            mgr_members
            .iter()
            .map(|m| {
                let mc = cfg.members.get(&m.user_id).cloned().unwrap_or_default();
                // 個別モードで編集する時の初期値（上書きがあればそれ、無ければ共通設定）
                let md = mc.display_override.as_ref().unwrap_or(&cfg.display);
                json!({
                    "has_override": mc.display_override.is_some(),
                    "display": display_json(md),
                    "image_mode": mc.image_mode.as_str(),
                    "img_silent": mc.img_silent,
                    "img_talk": mc.img_talk,
                    "id": m.user_id,
                    "name": m.display_name,
                    "avatar_url": m.avatar_url(64),
                    "speaking": talking.get(&m.user_id).copied().unwrap_or(false),
                })
            })
            .collect()
        };
        let (scene, d, mode) = {
            let c = lock(&p.config);
            (c.target_scene.clone().unwrap_or_default(), c.display.clone(), c.display_mode)
        };
        let v = json!({
            "status": status,
            "configured": configured,
            "scene": scene,
            "scenes": scene_names(),
            "members": members,
            "display_mode": mode.as_str(),
            "display": display_json(&d),
        });
        keep(&SNAPSHOT, &v.to_string())
    })
    .unwrap_or(c"{}".as_ptr())
}

/// アイコン画像（RGBA・アルファ乗算済み）。まだ無ければ null を返し、裏で取ってくる
#[no_mangle]
pub unsafe extern "C" fn dvo_avatar_rgba(url: *const c_char, w: *mut c_int, h: *mut c_int) -> *const u8 {
    guard("dvo_avatar_rgba", || {
        let url = cstr_to_string(url);
        let mut g = lock(&AVATARS);
        let map = g.get_or_insert_with(HashMap::new);
        match map.get(&url) {
            Some(Avatar::Ready(img)) => {
                let mut buf = lock(&AVATAR_BUF);
                buf.clear();
                buf.extend_from_slice(&img.data);
                *w = img.width as c_int;
                *h = img.height as c_int;
                buf.as_ptr()
            }
            Some(_) => std::ptr::null(),
            None => {
                // 入れ替わる人が多くても増え続けないよう、上限を超えたら取り終わった分を捨てる（必要なら取り直す）
                if map.len() >= AVATAR_CACHE_MAX {
                    map.retain(|_, a| matches!(a, Avatar::Loading));
                }
                map.insert(url.clone(), Avatar::Loading);
                std::thread::spawn(move || {
                    let r = images::fetch_avatar(&url);
                    let mut g = lock(&AVATARS);
                    if let Some(map) = g.as_mut() {
                        map.insert(url, r.map(Avatar::Ready).unwrap_or(Avatar::Failed));
                    }
                });
                std::ptr::null()
            }
        }
    })
    .unwrap_or(std::ptr::null())
}

/// Client ID・Client Secret を保存して、つなぎ直す。うまくいけば空の文字、だめなら理由の文を返す
#[no_mangle]
pub unsafe extern "C" fn dvo_save_credentials(id: *const c_char, secret: *const c_char) -> *const c_char {
    guard("dvo_save_credentials", || {
        let id = cstr_to_string(id).trim().to_string();
        let secret = cstr_to_string(secret).trim().to_string();
        if id.is_empty() || secret.is_empty() {
            return keep(&MESSAGE, "Client ID と Client Secret の両方を入れてください");
        }
        if !id.chars().all(|c| c.is_ascii_digit()) {
            return keep(&MESSAGE, "Client ID は数字だけの長い番号です。もう一度コピーして貼り付けてください");
        }
        let store = match CredentialStore::default_location() {
            Ok(s) => s,
            Err(e) => return keep(&MESSAGE, &format!("保存する場所が見つかりません（{e}）")),
        };
        if let Err(e) = store.save(&Credentials::new(id, secret)) {
            return keep(&MESSAGE, &format!("保存できませんでした（{e}）"));
        }
        log_info("Client ID と Client Secret を保存しました。Discordにつなぎ直します");
        start_discord(plugin());
        keep(&MESSAGE, "")
    })
    .unwrap_or(c"内部のエラーで保存できませんでした".as_ptr())
}

/// 保存した接続の情報を消して、つなぎを止める。うまくいけば空の文字
#[no_mangle]
pub extern "C" fn dvo_clear_credentials() -> *const c_char {
    guard("dvo_clear_credentials", || {
        let p = plugin();
        let store = match CredentialStore::default_location() {
            Ok(s) => s,
            Err(e) => return keep(&MESSAGE, &format!("保存する場所が見つかりません（{e}）")),
        };
        if let Err(e) = store.delete() {
            return keep(&MESSAGE, &format!("消せませんでした（{e}）"));
        }
        p.configured.store(false, Ordering::SeqCst);
        log_info("保存した接続の情報を消しました");
        // つなぎを止め（情報が無いので止まったまま）、画面の参加者も片づける
        start_discord(p);
        lock(&p.queue).push(discord_voice::VoiceEvent::ChannelChanged(None));
        unsafe { manager::process_queue(std::ptr::null_mut()) };
        keep(&MESSAGE, "")
    })
    .unwrap_or(c"内部のエラーで消せませんでした".as_ptr())
}

/// ドック（C++）からOBSのログへ1行出す
#[no_mangle]
pub unsafe extern "C" fn dvo_log_info(msg: *const c_char) {
    guard("dvo_log_info", || log_info(&cstr_to_string(msg)));
}

/// 参加者を並べるシーンを変える
#[no_mangle]
pub unsafe extern "C" fn dvo_set_scene(name: *const c_char) {
    guard("dvo_set_scene", || {
        let name = cstr_to_string(name);
        if !name.is_empty() {
            manager::change_scene(&name);
        }
    });
}

/// 表示の設定の使い方（shared＝みんな一括 / individual＝ひとりずつ個別）を変えて保存する。個別の上書きは消さない
#[no_mangle]
pub unsafe extern "C" fn dvo_set_display_mode(mode: *const c_char) {
    guard("dvo_set_display_mode", || {
        let p = plugin();
        lock(&p.config).display_mode = crate::config::DisplayMode::parse(&cstr_to_string(mode));
        p.save_config();
    });
}

/// 選んだ人の個別の設定を消して、共通設定に戻す
#[no_mangle]
pub unsafe extern "C" fn dvo_reset_member_display(user_id: *const c_char) {
    guard("dvo_reset_member_display", || {
        let Some(id) = target_user(user_id) else { return };
        let p = plugin();
        let changed = lock(&p.config).reset_display_override(&id);
        if changed {
            p.save_config();
        }
    });
}

/// 表示の設定を変えて保存する。`user_id` が空なら共通設定、あれば（個別モードの時）その人だけ。
/// すでに並んでいるソースにも、次の描画から効く
#[no_mangle]
pub unsafe extern "C" fn dvo_set_display(effect: *const c_char, intensity: c_int, color: *const c_char, user_id: *const c_char) {
    guard("dvo_set_display", || {
        let p = plugin();
        let (effect, intensity) = (Effect::parse(&cstr_to_string(effect)), i64::from(intensity).clamp(MIN_INTENSITY, MAX_INTENSITY));
        let color = crate::config::normalize_color(&cstr_to_string(color)).unwrap_or_else(|| crate::config::DEFAULT_EFFECT_COLOR.to_string());
        let ok = lock(&p.config).edit_display(target_user(user_id).as_deref(), |d| {
            d.effect = effect;
            d.intensity = intensity;
            d.effect_color = color;
        });
        if ok {
            p.save_config();
        }
    });
}

/// 名前の表示の設定（全員共通）を変えて保存する。すでに並んでいるソースにも、次の描画から効く
#[no_mangle]
pub unsafe extern "C" fn dvo_set_name(mode: *const c_char, size: c_int, align: *const c_char, gap: c_int, dx: c_int, dy: c_int, color: *const c_char, outline_color: *const c_char, outline: c_int, user_id: *const c_char) {
    guard("dvo_set_name", || {
        let p = plugin();
        let mode = NameMode::parse(&cstr_to_string(mode));
        let align = NameAlign::parse(&cstr_to_string(align));
        let color = crate::config::normalize_color(&cstr_to_string(color)).unwrap_or_else(|| crate::config::DEFAULT_NAME_COLOR.to_string());
        let outline_color = crate::config::normalize_color(&cstr_to_string(outline_color)).unwrap_or_else(|| crate::config::DEFAULT_NAME_OUTLINE_COLOR.to_string());
        let ok = lock(&p.config).edit_display(target_user(user_id).as_deref(), |d| {
            d.name_mode = mode;
            d.name_size = i64::from(size).clamp(MIN_NAME_SIZE, MAX_NAME_SIZE);
            d.name_align = align;
            d.name_color = color;
            d.name_outline_color = outline_color;
            d.name_outline = i64::from(outline).clamp(0, crate::config::MAX_NAME_OUTLINE);
            d.name_gap = i64::from(gap).clamp(0, MAX_NAME_GAP);
            d.name_dx = i64::from(dx).clamp(-MAX_NAME_OFFSET, MAX_NAME_OFFSET);
            d.name_dy = i64::from(dy).clamp(-MAX_NAME_OFFSET, MAX_NAME_OFFSET);
        });
        if ok {
            p.save_config();
        }
    });
}

/// アイコンの大きさ（大・中・小・そのまま）を変えて保存し、Discordアイコンの人にすぐ反映する（`user_id` があればその人だけ）
#[no_mangle]
pub unsafe extern "C" fn dvo_set_icon_size(size: *const c_char, user_id: *const c_char) {
    guard("dvo_set_icon_size", || {
        let size = IconSize::parse(&cstr_to_string(size));
        let p = plugin();
        let target = target_user(user_id);
        let ok = lock(&p.config).edit_display(target.as_deref(), |d| d.icon_size = size);
        if ok {
            p.save_config();
            manager::apply_icon_size(target.as_deref());
        }
    });
}

/// 左右反転を変えて保存する（`user_id` があればその人だけ）。描画は次のフレームから効く
#[no_mangle]
pub unsafe extern "C" fn dvo_set_flip(flip: c_int, user_id: *const c_char) {
    guard("dvo_set_flip", || {
        let p = plugin();
        let ok = lock(&p.config).edit_display(target_user(user_id).as_deref(), |d| d.flip_h = flip != 0);
        if ok {
            p.save_config();
        }
    });
}

/// 全員を入った順に左から右へ並べ直す（押した時だけ動かす）
#[no_mangle]
pub extern "C" fn dvo_arrange() {
    guard("dvo_arrange", || unsafe { manager::arrange_all(manager::ArrangeMode::Row) });
}

/// 全員を入った順に上から下へ並べ直す（押した時だけ動かす）
#[no_mangle]
pub extern "C" fn dvo_arrange_column() {
    guard("dvo_arrange_column", || unsafe { manager::arrange_all(manager::ArrangeMode::Column) });
}

/// 画面の外に出た人だけを画面内に呼ぶ（押した時だけ動かす）
#[no_mangle]
pub extern "C" fn dvo_bring_inside() {
    guard("dvo_bring_inside", || unsafe { manager::bring_inside_all() });
}

/// 参加者ひとりの絵の設定を変えて保存し、並んでいるソースにも反映する
#[no_mangle]
pub unsafe extern "C" fn dvo_set_member_image(user_id: *const c_char, mode: *const c_char, silent: *const c_char, talk: *const c_char) {
    guard("dvo_set_member_image", || {
        let id = cstr_to_string(user_id);
        if id.is_empty() {
            return;
        }
        let (mode, silent, talk) = (ImageMode::parse(&cstr_to_string(mode)), cstr_to_string(silent), cstr_to_string(talk));
        let p = plugin();
        {
            let mut c = lock(&p.config);
            let m = c.members.entry(id.clone()).or_default();
            m.image_mode = mode;
            m.img_silent = silent.clone();
            m.img_talk = talk.clone();
        }
        p.save_config();
        manager::apply_member_images(&id, mode, &silent, &talk);
    });
}

// ---- プロファイル（保存・開く・初期化）----

fn path_arg(p: *const c_char) -> std::path::PathBuf {
    std::path::PathBuf::from(unsafe { cstr_to_string(p) })
}

/// いまの設定を、プロファイルのファイルに書き出す。うまくいけば空の文字、だめなら理由の文を返す
#[no_mangle]
pub unsafe extern "C" fn dvo_profile_save(path: *const c_char) -> *const c_char {
    guard("dvo_profile_save", || {
        let path = path_arg(path);
        let p = plugin();
        // 動かした直後の位置も入るように、いまの位置・大きさを設定へ写してから書く
        manager::poll_transforms(std::ptr::null_mut());
        let profile = crate::profile::Profile::from_config(&lock(&p.config));
        match profile.save(&path) {
            Ok(()) => {
                log_info("プロファイルを保存しました");
                keep(&MESSAGE, "")
            }
            Err(e) => keep(&MESSAGE, &format!("保存できませんでした（{e}）")),
        }
    })
    .unwrap_or(c"内部のエラーで保存できませんでした".as_ptr())
}

/// プロファイルのファイルが読めるかだけを調べる（何も変えない）。読めれば空の文字、だめなら理由の文
#[no_mangle]
pub unsafe extern "C" fn dvo_profile_check(path: *const c_char) -> *const c_char {
    guard("dvo_profile_check", || match crate::profile::Profile::load(&path_arg(path)) {
        Ok(_) => keep(&MESSAGE, ""),
        Err(e) => keep(&MESSAGE, &e.message()),
    })
    .unwrap_or(c"このファイルは読み込めません".as_ptr())
}

/// プロファイルを読み込み、設定を置き換えて即反映・保存する。結果は JSON（`{"ok":真偽,"message":"知らせる文"}`）
#[no_mangle]
pub unsafe extern "C" fn dvo_profile_import(path: *const c_char) -> *const c_char {
    guard("dvo_profile_import", || {
        let profile = match crate::profile::Profile::load(&path_arg(path)) {
            Ok(p) => p,
            Err(e) => return keep(&MESSAGE, &json!({"ok": false, "message": e.message()}).to_string()),
        };
        let p = plugin();
        let missing = profile.apply_to(&mut lock(&p.config), |f| std::path::Path::new(f).is_file());
        p.save_config();
        manager::apply_profile_to_live(false);
        log_info("プロファイルを読み込みました");
        let msg = if missing > 0 {
            format!("設定を読み込みました。\n見つからない絵があります（{missing}人）。その人は、Discordのアイコンに戻しました。")
        } else {
            "設定を読み込みました。".to_string()
        };
        keep(&MESSAGE, &json!({"ok": true, "message": msg}).to_string())
    })
    .unwrap_or(c"{\"ok\":false,\"message\":\"内部のエラーで読み込めませんでした\"}".as_ptr())
}

/// 初期化：表示設定・個別設定・位置と大きさ・絵の指定を初期の状態に戻して即反映・保存する（接続の情報には触れない）
#[no_mangle]
pub extern "C" fn dvo_profile_reset() {
    guard("dvo_profile_reset", || {
        let p = plugin();
        crate::profile::reset_config(&mut lock(&p.config));
        p.save_config();
        unsafe { manager::apply_profile_to_live(true) };
        log_info("設定を初期の状態に戻しました");
    });
}
