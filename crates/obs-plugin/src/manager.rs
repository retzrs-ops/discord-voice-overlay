//! 参加者ごとのソースを、対象シーンに自動で追加・削除する（OBSの画面スレッドで動く）。
//!
//! いまのVCの参加者一覧と、シーンにある参加者ソースを見比べて、足りない人を足し、いない人を消す。
//! 消す前に位置と大きさをユーザーIDごとに保存し、次に足す時に戻す。
//! OBSを閉じた時にシーンに残ったソースは、次の起動時に片づける。

use std::collections::HashSet;
use std::sync::Mutex;
use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use discord_voice::{Member, VoiceEvent};

use crate::config::{IconSize, ImageMode, Size, Transform};
use crate::coords;
use crate::layout::{self, Rect};
use crate::persist::{self, Debounce};
use crate::ffi::{self, obs_scene_t, obs_sceneitem_t, obs_source_t, Vec2};
use crate::plugin::{cstr_to_string, cstring, guard, lock, log_info, log_warn, plugin, Plugin};
use crate::source::{self, get_str, SOURCE_ID};

#[derive(Default)]
pub struct Manager {
    /// いまのVCの参加者（入った順）
    pub members: Vec<Member>,
    /// シーンを触ってよいか（OBSの読み込みが済んでいるか）
    pub ready: bool,
}

impl Manager {
    fn apply(&mut self, ev: VoiceEvent) {
        match ev {
            VoiceEvent::ChannelChanged(None) => self.members.clear(),
            VoiceEvent::ChannelChanged(Some(c)) => self.members = c.members,
            VoiceEvent::MemberJoined(m) => match self.members.iter_mut().find(|x| x.user_id == m.user_id) {
                Some(x) => *x = m,
                None => self.members.push(m),
            },
            VoiceEvent::MemberUpdated(m) => {
                if let Some(x) = self.members.iter_mut().find(|x| x.user_id == m.user_id) {
                    *x = m;
                }
            }
            VoiceEvent::MemberLeft { user_id } => self.members.retain(|x| x.user_id != user_id),
            _ => {}
        }
    }
}

/// Discordの出来事を画面スレッドで処理する
pub unsafe extern "C" fn process_queue(_param: *mut c_void) {
    guard("process_queue", || {
        let p = plugin();
        if !p.alive.load(Ordering::SeqCst) {
            return;
        }
        let events = std::mem::take(&mut *lock(&p.queue));
        if events.is_empty() {
            return;
        }
        {
            let mut m = lock(&p.manager);
            for ev in events {
                m.apply(ev);
            }
        }
        sync(p);
    });
}

pub unsafe extern "C" fn on_frontend_event(event: c_int, _param: *mut c_void) {
    guard("on_frontend_event", || {
        let p = plugin();
        match event {
            ffi::OBS_FRONTEND_EVENT_FINISHED_LOADING | ffi::OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGED => {
                // 前回から残っている参加者ソースを片づけてから、いまの参加者を並べ直す
                clear_all(p, false);
                lock(&p.manager).ready = true;
                sync(p);
            }
            ffi::OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGING | ffi::OBS_FRONTEND_EVENT_EXIT => {
                lock(&p.manager).ready = false;
                clear_all(p, true);
            }
            _ => {}
        }
    });
}

// ---- シーンの中の参加者ソースを探す ----

unsafe fn is_ours(src: *mut obs_source_t) -> bool {
    !src.is_null() && cstr_to_string(ffi::obs_source_get_unversioned_id(src)) == SOURCE_ID.to_str().unwrap()
}

unsafe fn source_user_id(src: *mut obs_source_t) -> String {
    let settings = ffi::obs_source_get_settings(src);
    let id = get_str(settings, source::K_USER_ID);
    ffi::obs_data_release(settings);
    id
}

/// 見つけた参加者ソースの項目（参照を1つ持っているので、使い終わったら release する）
struct Found {
    item: *mut obs_sceneitem_t,
    /// 入っているグループの項目（参照を1つ持つ）。トップ直下なら null
    group: *mut obs_sceneitem_t,
    user_id: String,
}

/// 集めている途中の入れ物。いま見ているグループも持つ
struct Collect {
    out: Vec<Found>,
    group: *mut obs_sceneitem_t,
}

unsafe extern "C" fn collect_item(_scene: *mut obs_scene_t, item: *mut obs_sceneitem_t, param: *mut c_void) -> bool {
    let ctx = &mut *(param as *mut Collect);
    // グループの中のソースも探す（obs_scene_enum_items はトップの項目しか返さない）
    if ffi::obs_sceneitem_is_group(item) {
        let inner = ffi::obs_sceneitem_group_get_scene(item);
        if !inner.is_null() {
            let saved = ctx.group;
            ctx.group = item;
            ffi::obs_scene_enum_items(inner, collect_item, param);
            ctx.group = saved;
        }
        return true;
    }
    let src = ffi::obs_sceneitem_get_source(item);
    if is_ours(src) {
        ffi::obs_sceneitem_addref(item);
        if !ctx.group.is_null() {
            ffi::obs_sceneitem_addref(ctx.group);
        }
        ctx.out.push(Found { item, group: ctx.group, user_id: source_user_id(src) });
    }
    true
}

unsafe fn items_in(scene: *mut obs_scene_t) -> Vec<Found> {
    let mut ctx = Collect { out: Vec::new(), group: ptr::null_mut() };
    ffi::obs_scene_enum_items(scene, collect_item, &mut ctx as *mut _ as *mut c_void);
    ctx.out
}

/// 全シーンから参加者ソースを集める
unsafe fn items_in_all_scenes() -> Vec<Found> {
    let mut ctx = Collect { out: Vec::new(), group: ptr::null_mut() };
    ffi::obs_enum_scenes(collect_in_scene, &mut ctx as *mut _ as *mut c_void);
    ctx.out
}

unsafe extern "C" fn collect_in_scene(param: *mut c_void, scene_src: *mut obs_source_t) -> bool {
    let scene = ffi::obs_scene_from_source(scene_src);
    if !scene.is_null() {
        let ctx = &mut *(param as *mut Collect);
        ctx.group = ptr::null_mut();
        ffi::obs_scene_enum_items(scene, collect_item, param);
    }
    true
}

/// 参加者ソースを入れるグループの名前
const GROUP_NAME: &str = "ボイスオーバーレイ";

fn group_name_n(i: u32) -> String {
    if i == 1 { GROUP_NAME.to_string() } else { format!("{GROUP_NAME} ({i})") }
}

/// そのシーンにある参加者用グループの項目を探す（無ければ null）。参照は増えない
unsafe fn find_group(scene: *mut obs_scene_t) -> *mut obs_sceneitem_t {
    for i in 1..=20 {
        let g = ffi::obs_scene_get_group(scene, cstring(&group_name_n(i)).as_ptr());
        if !g.is_null() {
            return g;
        }
    }
    ptr::null_mut()
}

/// 参加者用グループを探し、無ければ作る。グループの中のシーンを返す
unsafe fn ensure_group(scene: *mut obs_scene_t) -> *mut obs_scene_t {
    let mut g = find_group(scene);
    if g.is_null() {
        // 同じ名前のソースがすでにあれば、番号をつけた名前にする
        let mut name = group_name_n(1);
        for i in 1..=20 {
            name = group_name_n(i);
            let s = ffi::obs_get_source_by_name(cstring(&name).as_ptr());
            if s.is_null() {
                break;
            }
            ffi::obs_source_release(s);
        }
        g = ffi::obs_scene_add_group(scene, cstring(&name).as_ptr());
        if g.is_null() {
            log_warn(&format!("グループ「{name}」を作れませんでした"));
            return ptr::null_mut();
        }
        log_info(&format!("グループ「{name}」を作りました"));
    }
    ffi::obs_sceneitem_group_get_scene(g)
}

unsafe extern "C" fn count_item(_scene: *mut obs_scene_t, _item: *mut obs_sceneitem_t, param: *mut c_void) -> bool {
    *(param as *mut usize) += 1;
    true
}

/// グループの拡大率が 0 以下・不正なら 1 に戻す（空のグループで大きさが 0 になると、次に入った人が見えなくなる）
unsafe fn reset_bad_group_scale(group: *mut obs_sceneitem_t) {
    if group.is_null() {
        return;
    }
    let mut scale = Vec2::default();
    ffi::obs_sceneitem_get_scale(group, &mut scale);
    let bad = |v: f32| !v.is_finite() || v <= 1e-6;
    if bad(scale.x) || bad(scale.y) {
        let fix = |v: f32| if bad(v) { 1.0 } else { v };
        ffi::obs_sceneitem_set_scale(group, &Vec2 { x: fix(scale.x), y: fix(scale.y) });
        log_info("参加者グループの大きさが不正だったので 1 に戻しました");
    }
}

/// 参加者用グループが空なら消す
unsafe fn remove_group_if_empty(scene: *mut obs_scene_t) {
    let g = find_group(scene);
    if g.is_null() {
        return;
    }
    let inner = ffi::obs_sceneitem_group_get_scene(g);
    let mut n: usize = 0;
    if !inner.is_null() {
        ffi::obs_scene_enum_items(inner, count_item, &mut n as *mut _ as *mut c_void);
    }
    if n == 0 {
        ffi::obs_sceneitem_remove(g);
        log_info("空になったグループを消しました");
    }
}

/// 参加者の項目をシーンから外し、その元のソースも消す（参加者ごとの専用ソースなので安全）。
/// OBS 31 で、項目を消してもアイコンが残る報告があったための念押し
unsafe fn remove_participant(f: &Found) {
    let src = ffi::obs_sceneitem_get_source(f.item);
    // 項目を消すとソースの参照も外れることがあるので、先に参照を確保しておく
    let held = if src.is_null() { ptr::null_mut() } else { ffi::obs_source_get_ref(src) };
    ffi::obs_sceneitem_remove(f.item);
    if !held.is_null() {
        ffi::obs_source_remove(held);
        ffi::obs_source_release(held);
    }
    log_info(&format!("「{}」さんを消しました", f.user_id));
}

unsafe fn release_all(found: Vec<Found>) {
    for f in found {
        ffi::obs_sceneitem_release(f.item);
        if !f.group.is_null() {
            ffi::obs_sceneitem_release(f.group);
        }
    }
}

/// OBS が持っている位置・拡大率（グループの中なら、グループからの相対）をそのまま読む
unsafe fn read_raw(item: *mut obs_sceneitem_t) -> Transform {
    let mut pos = Vec2::default();
    let mut scale = Vec2::default();
    ffi::obs_sceneitem_get_pos(item, &mut pos);
    ffi::obs_sceneitem_get_scale(item, &mut scale);
    Transform { x: pos.x, y: pos.y, sx: scale.x, sy: scale.y }
}

/// グループの項目の、いまの位置・拡大率。トップ直下（null）なら None
unsafe fn group_transform(group: *mut obs_sceneitem_t) -> Option<Transform> {
    if group.is_null() { None } else { Some(read_raw(group)) }
}

/// いまの項目の、画面（キャンバス）の絶対座標での位置・拡大率を読む
unsafe fn read_transform(f: &Found) -> Transform {
    coords::to_abs(group_transform(f.group).as_ref(), &read_raw(f.item))
}

/// 絶対座標で位置・拡大率を置く（グループの中なら相対に直して書く）
unsafe fn write_transform(item: *mut obs_sceneitem_t, group: *mut obs_sceneitem_t, abs: &Transform) {
    let rel = coords::to_rel(group_transform(group).as_ref(), abs);
    ffi::obs_sceneitem_set_pos(item, &Vec2 { x: rel.x, y: rel.y });
    ffi::obs_sceneitem_set_scale(item, &Vec2 { x: rel.sx, y: rel.sy });
}

/// グループの再計算を止めて `body` を実行し、終わったらまとめて再計算させる
unsafe fn deferred<R>(group: *mut obs_sceneitem_t, body: impl FnOnce() -> R) -> R {
    if !group.is_null() {
        ffi::obs_sceneitem_defer_group_resize_begin(group);
    }
    let r = body();
    if !group.is_null() {
        ffi::obs_sceneitem_defer_group_resize_end(group);
    }
    r
}

/// 控えておいた絶対位置に全員を置き直す。グループの原点が動いても、見た目の位置は変えない。
/// 置いたあとにまだずれていれば、最大2回やり直す
unsafe fn restore_all(keep: &[(&Found, Transform)]) {
    let off = |f: &Found, want: &Transform| {
        let now = read_transform(f);
        (now.x - want.x).abs() > 0.01 || (now.y - want.y).abs() > 0.01
            || (now.sx - want.sx).abs() > 1e-4 || (now.sy - want.sy).abs() > 1e-4
    };
    for _ in 0..3 {
        // ずれている人だけ書き直す（ずれていない人は触らず、誤差を積まない）
        let dirty: Vec<&(&Found, Transform)> = keep.iter().filter(|(f, w)| off(f, w)).collect();
        if dirty.is_empty() {
            return;
        }
        let group = keep.iter().map(|(f, _)| f.group).find(|g| !g.is_null()).unwrap_or(ptr::null_mut());
        deferred(group, || {
            for (f, want) in dirty {
                write_transform(f.item, f.group, want);
            }
        });
    }
}

/// 位置と拡大率を設定に覚える（保存まではしない）。
/// `overwrite` が false なら、すでに保存値がある人は上書きしない（前回から残ったソースの値は古いことがあるため）。
/// 絵の大きさがまだ 0 の読み込み途中や、不正な値も、保存値があれば上書きしない
unsafe fn remember_transform(p: &Plugin, f: &Found, overwrite: bool) {
    if f.user_id.is_empty() {
        return;
    }
    let now = read_transform(f);
    let src = ffi::obs_sceneitem_get_source(f.item);
    let loading = src.is_null() || ffi::obs_source_get_width(src) == 0 || ffi::obs_source_get_height(src) == 0;
    let kind = tracked_kind(&f.user_id);
    // display_size は obs_source_get_width（＝ソースの状態の鍵を取る）を呼ぶので、設定の鍵を持つ前に済ませる。
    // 描画スレッドの video_tick は「ソースの状態の鍵 → 設定の鍵」の順に取るため、逆順で取ると固まる
    let size = display_size(src, &now);
    let mut c = lock(&p.config);
    let e = c.members.entry(f.user_id.clone()).or_default();
    if e.transform.is_some() && (!overwrite || loading) {
        return;
    }
    if persist::is_valid(&now) {
        e.transform = Some(now);
        if let Some(k) = kind {
            e.set_slot(k, now);
        }
        if let Some(sz) = size {
            e.size = Some(sz);
        }
    }
}

/// 画面に表示される大きさ（絵の大きさ × 拡大率）。絵の大きさがまだ 0 なら None
unsafe fn display_size(src: *mut obs_source_t, t: &Transform) -> Option<Size> {
    if src.is_null() {
        return None;
    }
    let (iw, ih) = (ffi::obs_source_get_width(src) as f32, ffi::obs_source_get_height(src) as f32);
    if iw <= 0.0 || ih <= 0.0 {
        return None;
    }
    Some(Size { w: iw * t.sx.abs(), h: ih * t.sy.abs() })
}

fn same_size(a: Option<&Size>, b: Option<&Size>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a.w - b.w).abs() < 0.5 && (a.h - b.h).abs() < 0.5,
        (None, None) => true,
        _ => false,
    }
}

/// 参加者ソースを調べる間隔と、動きが止まってから保存するまでの待ち
const POLL_INTERVAL_MS: u64 = 1000;
const SAVE_QUIET: Duration = Duration::from_millis(1000);

static DEBOUNCE: Mutex<Debounce> = Mutex::new(Debounce { last_change: None });

/// 約1秒ごとに画面スレッドで呼ばれる。動かした位置・大きさを設定に反映し、動きが止まったら1回だけ保存する
pub unsafe extern "C" fn poll_transforms(_param: *mut c_void) {
    guard("poll_transforms", || {
        let p = plugin();
        if !p.alive.load(Ordering::SeqCst) || !lock(&p.manager).ready {
            return;
        }
        let found = items_in_all_scenes();
        // OBS の関数（obs_source_get_width など。ソースの状態の鍵を取る）は、設定の鍵を持つ前にすべて呼んで集めておく。
        // 設定の鍵を持ったまま呼ぶと、描画スレッドの video_tick（状態の鍵 → 設定の鍵の順）と鍵の取り合いで固まる
        let mut samples: Vec<(String, Transform, Option<Size>, Option<ImageMode>)> = Vec::new();
        for f in &found {
            if f.user_id.is_empty() {
                continue;
            }
            let src = ffi::obs_sceneitem_get_source(f.item);
            if src.is_null() || ffi::obs_source_get_width(src) == 0 {
                continue;
            }
            let now = read_transform(f);
            if !persist::is_valid(&now) {
                continue;
            }
            samples.push((f.user_id.clone(), now, display_size(src, &now), tracked_kind(&f.user_id)));
        }
        release_all(found);
        let mut any = false;
        {
            let mut c = lock(&p.config);
            for (user_id, now, size, kind) in samples {
                let e = c.members.entry(user_id).or_default();
                if persist::differs(e.transform.as_ref(), &now) {
                    e.transform = Some(now);
                    any = true;
                }
                // 種類の切り替え待ち（設定の種類と置いてある絵の種類が違う間）は、種類ごとの分を書かない
                if let Some(k) = kind.filter(|k| *k == e.image_mode) {
                    if persist::differs(e.slot(k).as_ref(), &now) {
                        e.set_slot(k, now);
                        any = true;
                    }
                }
                if size.is_some() && !same_size(e.size.as_ref(), size.as_ref()) {
                    e.size = size;
                    any = true;
                }
            }
        }
        let mut d = lock(&DEBOUNCE);
        let t = Instant::now();
        if any {
            d.changed(t);
        } else if d.take_due(t, SAVE_QUIET) {
            drop(d);
            p.save_config();
        }
    });
}

/// 使用状況を OBS のログに1行出す（5分ごと。メモリ・ハンドル・スレッドの増え方を後から見るため）
fn log_usage() {
    let p = plugin();
    let participants = lock(&p.manager).members.len();
    let held = retained_count() + crate::dock::avatar_cache_len();
    let u = crate::usage::sample(participants, held);
    log_info(&crate::usage::format_line(&u));
}

/// 調べる用の裏スレッド（約1秒ごとに画面スレッドへ仕事を頼むだけ）。OBSを閉じる時に止めて待つ
static POLLER: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

/// 画面スレッドに頼んだ poll_transforms がまだ済んでいない
static POLL_QUEUED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

unsafe extern "C" fn poll_task(param: *mut c_void) {
    POLL_QUEUED.store(false, Ordering::SeqCst);
    poll_transforms(param);
}

/// 保持している項目の数（試験の目安用。増え続けていないかをログで見る）
pub fn retained_count() -> usize {
    let p = plugin();
    lock(&CHECKED).len() + lock(&KINDS).len() + lock(&PENDING).len() + lock(&p.talking).len() + lock(&p.queue).len() + lock(&p.config).members.len()
}

pub fn start_poller() {
    let h = std::thread::spawn(|| {
        let mut waited = 0;
        let mut usage_log = crate::usage::Throttle::new(crate::usage::LOG_INTERVAL);
        while plugin().alive.load(Ordering::SeqCst) {
            if usage_log.due(Instant::now()) {
                log_usage();
            }
            std::thread::sleep(Duration::from_millis(100));
            waited += 100;
            if waited >= POLL_INTERVAL_MS {
                waited = 0;
                // 前の仕事がまだ終わっていない間（画面スレッドが忙しい間）は、積み増さない
                if !POLL_QUEUED.swap(true, Ordering::SeqCst) {
                    unsafe { ffi::obs_queue_task(ffi::OBS_TASK_UI, poll_task, ptr::null_mut(), false) };
                }
            }
        }
    });
    *lock(&POLLER) = Some(h);
}

pub fn stop_poller() {
    if let Some(h) = lock(&POLLER).take() {
        let _ = h.join();
    }
}

/// すべてのシーンから参加者ソースを消す（位置は覚えておく）
/// `overwrite` が false の時は、保存値がある人の位置を上書きしない（起動時に前回のソースを片づける場合）
unsafe fn clear_all(p: &Plugin, overwrite: bool) {
    let found = items_in_all_scenes();
    lock(&CHECKED).clear();
    lock(&KINDS).clear();
    lock(&PENDING).clear();
    if found.is_empty() {
        return;
    }
    for f in &found {
        remember_transform(p, f, overwrite);
        ffi::obs_sceneitem_remove(f.item);
    }
    log_info(&format!("参加者ソースを {} 個片づけました", found.len()));
    release_all(found);
    p.save_config();
}

/// 並んでいる、その人のソースの絵の設定を書き換える（画面スレッドで呼ぶ）
pub unsafe fn apply_member_images(user_id: &str, mode: ImageMode, silent: &str, talk: &str) {
    let found = items_in_all_scenes();
    for f in &found {
        if f.user_id != user_id {
            continue;
        }
        let src = ffi::obs_sceneitem_get_source(f.item);
        if src.is_null() {
            continue;
        }
        let settings = ffi::obs_source_get_settings(src);
        let set = |k: &std::ffi::CStr, v: &str| ffi::obs_data_set_string(settings, k.as_ptr(), cstring(v).as_ptr());
        set(source::K_IMAGE_MODE, mode.as_str());
        set(source::K_IMG_SILENT, silent);
        set(source::K_IMG_TALK, talk);
        ffi::obs_source_update(src, settings);
        ffi::obs_data_release(settings);
    }
    release_all(found);
}

/// プロファイルを読み込んだ・初期化した直後に、設定の中身を並んでいる人たちへ反映する（画面スレッドで呼ぶ）。
/// 絵の設定を書き直し、種類ごとの位置と大きさを置く。保存した位置が無い人は、`reset` なら新しい人と同じく
/// 入った順の初期配置にし、そうでなければいまの場所のままにする
pub unsafe fn apply_profile_to_live(reset: bool) {
    let p = plugin();
    let live: Vec<(String, String)> = lock(&p.manager).members.iter().map(|m| (m.user_id.clone(), m.display_name.clone())).collect();
    let cfgs: Vec<(String, crate::config::MemberConfig)> = {
        let mut c = lock(&p.config);
        live.iter()
            .map(|(id, name)| {
                let e = c.members.entry(id.clone()).or_default();
                e.display_name = name.clone();
                (id.clone(), e.clone())
            })
            .collect()
    };
    for (id, m) in &cfgs {
        apply_member_images(id, m.image_mode, &m.img_silent, &m.img_talk);
    }
    relayout(|found, _cw, ch, moved| {
        for f in found {
            let Some((_, m)) = cfgs.iter().find(|(id, _)| *id == f.user_id) else { continue };
            let saved = m.slot(m.image_mode).or(m.transform).filter(persist::is_valid);
            let want = match saved {
                Some(t) => t,
                None if reset => {
                    // 新しい人と同じ（まず左下に置き、絵の大きさが分かったら入った順の場所へ）
                    lock(&PENDING).retain(|u| *u != f.user_id);
                    lock(&PENDING).push(f.user_id.clone());
                    let s = if m.image_mode == ImageMode::Avatar { 0.6 } else { 1.0 };
                    Transform { x: layout::LEFT_MARGIN, y: (ch - layout::BOTTOM_MARGIN - 200.0 * s).max(0.0), sx: s, sy: s }
                }
                None => continue,
            };
            if saved.is_some() {
                lock(&PENDING).retain(|u| *u != f.user_id);
            }
            // 絵の種類の切り替えと取り違えて、大きさを直されないようにする
            lock(&CHECKED).retain(|(u, _)| *u != f.user_id);
            set_tracked_kind(&f.user_id, m.image_mode);
            write_transform(f.item, f.group, &want);
            moved.push((f.item, want));
        }
    });
    if reset {
        check_layout(ptr::null_mut());
    }
    p.save_config();
}

/// 並べるシーンを変える（画面スレッドで呼ぶ）。前のシーンの参加者は片づけて、新しいシーンに並べ直す
pub unsafe fn change_scene(name: &str) {
    let p = plugin();
    if lock(&p.config).target_scene.as_deref() == Some(name) {
        return;
    }
    clear_all(p, true);
    // 前のシーンのグループが空なら消す
    let old = lock(&p.config).target_scene.clone();
    if let Some(old) = old {
        let s = ffi::obs_get_source_by_name(cstring(&old).as_ptr());
        if !s.is_null() {
            let sc = ffi::obs_scene_from_source(s);
            if !sc.is_null() {
                remove_group_if_empty(sc);
            }
            ffi::obs_source_release(s);
        }
    }
    lock(&p.config).target_scene = Some(name.to_string());
    p.save_config();
    log_info(&format!("参加者はシーン「{name}」に並べます"));
    sync(p);
}

/// 参加者を並べるシーン（参照つき）。設定のシーンが無ければ、いまのシーンを使って覚える
unsafe fn target_scene(p: &Plugin) -> *mut obs_source_t {
    let name = lock(&p.config).target_scene.clone();
    if let Some(name) = name {
        let s = ffi::obs_get_source_by_name(cstring(&name).as_ptr());
        if !s.is_null() {
            if !ffi::obs_scene_from_source(s).is_null() {
                return s;
            }
            ffi::obs_source_release(s);
        }
    }
    let s = ffi::obs_frontend_get_current_scene();
    if !s.is_null() {
        let name = cstr_to_string(ffi::obs_source_get_name(s));
        log_info(&format!("参加者はシーン「{name}」に並べます"));
        lock(&p.config).target_scene = Some(name);
        p.save_config();
    }
    s
}

/// いまのVCの参加者とシーンを見比べて、足りない人を足し、いない人を消す
unsafe fn sync(p: &Plugin) {
    let (members, ready) = {
        let m = lock(&p.manager);
        (m.members.clone(), m.ready)
    };
    if !ready {
        return;
    }
    let scene_src = target_scene(p);
    if scene_src.is_null() {
        log_warn("参加者を並べるシーンが見つかりません");
        return;
    }
    let scene = ffi::obs_scene_from_source(scene_src);
    let found = items_in(scene);

    // 追加・削除でグループの原点が動いても、残る人の見た目の位置は変えない。
    // 先に全員の絶対位置を控え、グループの再計算をまとめて止め、済んだあとに置き直す
    let group = find_group(scene);
    reset_bad_group_scale(group);
    let mut keep: Vec<(Found, Transform)> = Vec::new();
    let mut shown = HashSet::new();
    let mut changed = false;
    let mut to_remove: Vec<Found> = Vec::new();
    for f in found {
        let wanted = members.iter().any(|m| m.user_id == f.user_id);
        // いない人と、同じ人の2つ目以降は消す
        if !wanted || !shown.insert(f.user_id.clone()) {
            to_remove.push(f);
        } else {
            let t = read_transform(&f);
            keep.push((f, t));
        }
    }
    deferred(group, || {
        for f in &to_remove {
            remember_transform(p, f, true);
            lock(&PENDING).retain(|u| *u != f.user_id);
            if !members.iter().any(|m| m.user_id == f.user_id) {
                // 抜けた人の「大きさ・種類の覚え」を残さない（人が入れ替わるたびに増えるのを防ぐ）
                lock(&CHECKED).retain(|(u, _)| *u != f.user_id);
                lock(&KINDS).retain(|(u, _)| *u != f.user_id);
            }
            remove_participant(f);
            changed = true;
        }
        for m in members.iter() {
            if !shown.contains(&m.user_id) {
                if let Some((item, t)) = add_member(p, scene_src, scene, m) {
                    let g = find_group(scene);
                    ffi::obs_sceneitem_addref(item);
                    if !g.is_null() {
                        ffi::obs_sceneitem_addref(g);
                    }
                    keep.push((Found { item, group: g, user_id: m.user_id.clone() }, t));
                }
                changed = true;
            }
        }
    });
    release_all(to_remove);
    // 数え直し：いるはずのない人（や同じ人の2つ目）が残っていたら、もう一度消す
    let leftover = items_in(scene);
    let mut seen = HashSet::new();
    let mut again = false;
    for f in &leftover {
        let wanted = members.iter().any(|m| m.user_id == f.user_id);
        if !wanted || !seen.insert(f.user_id.clone()) {
            log_warn(&format!("「{}」さんがシーンに残っています。もう一度消します", f.user_id));
            remove_participant(f);
            again = true;
        }
    }
    release_all(leftover);
    if again {
        changed = true;
        let n = items_in(scene);
        let bad = n.iter().filter(|f| !members.iter().any(|m| m.user_id == f.user_id)).count();
        release_all(n);
        if bad > 0 {
            log_warn(&format!("消したあとも {bad} 人分が残っています"));
        }
    }
    let refs: Vec<(&Found, Transform)> = keep.iter().map(|(f, t)| (f, *t)).collect();
    restore_all(&refs);
    let none_left = keep.is_empty();
    release_all(keep.into_iter().map(|(f, _)| f).collect());
    if none_left {
        // 全員が抜けて空になったグループは消す（残すと、座標が不正なまま次の人が入ってくるため）
        remove_group_if_empty(scene);
    }
    if changed {
        p.save_config();
    }
    ffi::obs_source_release(scene_src);
}

unsafe fn unique_name(base: &str) -> String {
    for i in 1.. {
        let name = if i == 1 { base.to_string() } else { format!("{base} ({i})") };
        let s = ffi::obs_get_source_by_name(cstring(&name).as_ptr());
        if s.is_null() {
            return name;
        }
        ffi::obs_source_release(s);
    }
    unreachable!()
}

/// 追加した項目（参照は増やしていない）と、置きたい絶対位置を返す
unsafe fn add_member(p: &Plugin, scene_src: *mut obs_source_t, scene: *mut obs_scene_t, m: &Member) -> Option<(*mut obs_sceneitem_t, Transform)> {
    let cfg = {
        let mut c = lock(&p.config);
        let e = c.members.entry(m.user_id.clone()).or_default();
        e.display_name = m.display_name.clone();
        e.clone()
    };

    let settings = ffi::obs_data_create();
    let set = |k: &std::ffi::CStr, v: &str| ffi::obs_data_set_string(settings, k.as_ptr(), cstring(v).as_ptr());
    set(source::K_USER_ID, &m.user_id);
    set(source::K_DISPLAY_NAME, &m.display_name);
    set(source::K_AVATAR_URL, &m.avatar_url(256));
    set(source::K_IMAGE_MODE, cfg.image_mode.as_str());
    set(source::K_IMG_SILENT, &cfg.img_silent);
    set(source::K_IMG_TALK, &cfg.img_talk);

    let name = unique_name(&format!("Discord: {}", m.display_name));
    let src = ffi::obs_source_create(SOURCE_ID.as_ptr(), cstring(&name).as_ptr(), settings, ptr::null_mut());
    ffi::obs_data_release(settings);
    if src.is_null() {
        log_warn(&format!("「{name}」を作れませんでした"));
        return None;
    }
    let group_scene = ensure_group(scene);
    let item = if group_scene.is_null() { ptr::null_mut() } else { ffi::obs_scene_add(group_scene, src) };
    ffi::obs_source_release(src);
    if item.is_null() {
        log_warn(&format!("「{name}」をシーンに置けませんでした"));
        return None;
    }

    if cfg.transform.is_none() {
        let mut pend = lock(&PENDING);
        pend.retain(|u| *u != m.user_id);
        pend.push(m.user_id.clone());
    }
    let t = cfg.transform.unwrap_or_else(|| {
        // 初めての人は、まず左下に置く（絵の大きさが分かったら check_layout が入った順の場所に置く）
        let h = ffi::obs_source_get_height(scene_src) as f32;
        let s = if cfg.image_mode == ImageMode::Avatar { 0.6 } else { 1.0 };
        Transform { x: layout::LEFT_MARGIN, y: (h - layout::BOTTOM_MARGIN - 200.0 * s).max(0.0), sx: s, sy: s }
    });
    lock(&CHECKED).retain(|(u, _)| *u != m.user_id);
    lock(&KINDS).retain(|(u, _)| *u != m.user_id);
    write_transform(item, find_group(scene), &t);
    log_info(&format!("「{name}」を追加しました"));
    // obs_scene_add が返す項目は参照を増やしていない（呼び出し側で必要なら addref する）
    Some((item, t))
}

// ---- 絵を画面内に収める ----

/// Discordアイコンの人（画像ファイルの人ではない）で、大きさの指定（大・中・小）があれば、その一辺（px）
fn avatar_px(p: &Plugin, user_id: &str) -> Option<f32> {
    let c = lock(&p.config);
    let avatar = c.members.get(user_id).map_or(true, |m| m.image_mode == ImageMode::Avatar);
    if avatar { layout::icon_px(c.effective_display(user_id).icon_size) } else { None }
}

/// 対象シーンの参加者ソースを集めて `body` に渡す。`body` が書いた位置は（moved に入れれば）そのまま残し、
/// 他の人の見た目の位置は、グループの原点が動いても変えない
unsafe fn relayout(body: impl FnOnce(&[Found], f32, f32, &mut Vec<(*mut obs_sceneitem_t, Transform)>)) {
    let p = plugin();
    if !p.alive.load(Ordering::SeqCst) || !lock(&p.manager).ready {
        return;
    }
    let scene_src = target_scene(p);
    if scene_src.is_null() {
        return;
    }
    let (cw, ch) = (ffi::obs_source_get_width(scene_src) as f32, ffi::obs_source_get_height(scene_src) as f32);
    let found = items_in(ffi::obs_scene_from_source(scene_src));
    if cw > 0.0 && ch > 0.0 && !found.is_empty() {
        let before: Vec<(&Found, Transform)> = found.iter().map(|f| (f, read_transform(f))).collect();
        let group = found.iter().map(|f| f.group).find(|g| !g.is_null()).unwrap_or(ptr::null_mut());
        let mut moved: Vec<(*mut obs_sceneitem_t, Transform)> = Vec::new();
        deferred(group, || body(&found, cw, ch, &mut moved));
        let keep: Vec<(&Found, Transform)> = before
            .into_iter()
            .map(|(f, t)| match moved.iter().find(|(i, _)| *i == f.item) { Some((_, w)) => (f, *w), None => (f, t) })
            .collect();
        restore_all(&keep);
        if !moved.is_empty() {
            for f in &found {
                if moved.iter().any(|(i, _)| *i == f.item) {
                    remember_transform(p, f, true);
                }
            }
            p.save_config();
        }
    }
    release_all(found);
    ffi::obs_source_release(scene_src);
}

/// アイコンの大きさ（大・中・小）を、Discordアイコンの人に反映する（画面スレッドで呼ぶ）。
/// 左端と下端は保つ。重なっても整列を押すまでは放置する。「そのまま」なら何もしない。
/// `only` があればその人だけ（個別モード）、無ければ全員（各自の有効な設定の大きさで）
pub unsafe fn apply_icon_size(only: Option<&str>) {
    let size: IconSize = {
        let c = lock(&plugin().config);
        c.effective_display(only.unwrap_or("")).icon_size
    };
    if size == IconSize::Keep && only.is_some() {
        return;
    }
    if size == IconSize::Keep && lock(&plugin().config).display_mode == crate::config::DisplayMode::Shared {
        return;
    }
    relayout(|found, _cw, _ch, moved| {
        for f in found {
            if only.is_some_and(|u| u != f.user_id) {
                continue;
            }
            let Some(px) = avatar_px(plugin(), &f.user_id) else { continue };
            let src = ffi::obs_sceneitem_get_source(f.item);
            let (iw, ih) = (ffi::obs_source_get_width(src) as f32, ffi::obs_source_get_height(src) as f32);
            let Some(r) = item_rect(f) else { continue };
            let n = layout::resize_keep_bottom_left(&r, px);
            let want = Transform { x: n.x, y: n.y, sx: px / iw, sy: px / ih };
            write_transform(f.item, f.group, &want);
            moved.push((f.item, want));
        }
    });
}

/// 並べ方
#[derive(Clone, Copy)]
pub enum ArrangeMode {
    /// 入った順に左から右へ、下端をそろえる
    Row,
    /// 入った順に上から下へ、左端をそろえる
    Column,
}

/// 画面（キャンバス）の外へ出ている人（完全に外・半分以上はみ出し）だけを画面内に呼ぶ（押した時だけ）。位置は保存する
pub unsafe fn bring_inside_all() {
    relayout(|found, cw, ch, moved| {
        let mut n = 0;
        for f in found {
            let Some(r) = item_rect(f) else { continue };
            let Some(pl) = layout::bring_inside(&r, cw, ch) else { continue };
            let cur = read_transform(f);
            let want = Transform { x: pl.x, y: pl.y, sx: cur.sx * pl.k, sy: cur.sy * pl.k };
            write_transform(f.item, f.group, &want);
            moved.push((f.item, want));
            lock(&PENDING).retain(|u| *u != f.user_id);
            n += 1;
        }
        log_info(&format!("画面の外にいた {n} 人を画面内に呼びました"));
    });
}

/// 全員を入った順に並べ直す（画面スレッドで呼ぶ。押した時だけ）。位置は保存する
pub unsafe fn arrange_all(mode: ArrangeMode) {
    let p = plugin();
    let order: Vec<String> = lock(&p.manager).members.iter().map(|m| m.user_id.clone()).collect();
    relayout(|found, cw, ch, moved| {
        // 入った順（見つからない・絵の大きさが未定の人は後回しで対象外）
        let mut list: Vec<(&Found, Rect)> = Vec::new();
        for uid in &order {
            if let Some(f) = found.iter().find(|f| f.user_id == *uid) {
                if let Some(r) = item_rect(f) {
                    list.push((f, r));
                }
            }
        }
        let sizes: Vec<(f32, f32)> = list.iter().map(|(_, r)| (r.w, r.h)).collect();
        let plans = match mode {
            ArrangeMode::Row => layout::plan_row(cw, ch, &sizes),
            ArrangeMode::Column => layout::plan_column(cw, ch, &sizes),
        };
        for ((f, _), pl) in list.iter().zip(plans) {
            let cur = read_transform(f);
            let want = Transform { x: pl.x, y: pl.y, sx: cur.sx * pl.k, sy: cur.sy * pl.k };
            write_transform(f.item, f.group, &want);
            moved.push((f.item, want));
            lock(&PENDING).retain(|u| *u != f.user_id);
        }
        let how = match mode {
            ArrangeMode::Row => "横に",
            ArrangeMode::Column => "縦に",
        };
        log_info(&format!("{} 人を入った順に{how}並べ直しました", list.len()));
    });
}

/// 保存済みの位置が無く、絵の大きさが分かったら「入った順」の場所に置く人（入った順）
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// 参加者ごとに、最後に枠内かどうかを調べた時の絵の大きさ（同じ大きさのうちは繰り返さない）
static CHECKED: Mutex<Vec<(String, (u32, u32))>> = Mutex::new(Vec::new());

/// 参加者ごとに、いま置いてある絵がどの種類（アイコン／キャラ絵）の分か。
/// 種類を切り替えた直後は、絵が読み込まれて大きさが変わるまで古い種類のままにして、位置を取り違えて保存しない
static KINDS: Mutex<Vec<(String, ImageMode)>> = Mutex::new(Vec::new());

fn tracked_kind(uid: &str) -> Option<ImageMode> {
    lock(&KINDS).iter().find(|(u, _)| u == uid).map(|(_, k)| *k)
}

fn set_tracked_kind(uid: &str, k: ImageMode) {
    let mut v = lock(&KINDS);
    match v.iter_mut().find(|(u, _)| u == uid) {
        Some((_, x)) => *x = k,
        None => v.push((uid.to_string(), k)),
    }
}

/// 絵の大きさが決まった・変わった時に、画面スレッドで呼ぶ（source.rs から予約される）。
/// 保存のない新しい人だけを入った順の場所に置く。それ以外の人（保存済み・置き済み）には触らない。
pub unsafe extern "C" fn check_layout(_param: *mut c_void) {
    guard("check_layout", || {
        let p = plugin();
        if !p.alive.load(Ordering::SeqCst) || !lock(&p.manager).ready {
            return;
        }
        let scene_src = target_scene(p);
        if scene_src.is_null() {
            return;
        }
        let (cw, ch) = (ffi::obs_source_get_width(scene_src) as f32, ffi::obs_source_get_height(scene_src) as f32);
        let found = items_in(ffi::obs_scene_from_source(scene_src));
        if cw > 0.0 && ch > 0.0 {
            fix_layout(&found, cw, ch);
        }
        release_all(found);
        ffi::obs_source_release(scene_src);
    });
}

unsafe fn item_rect(f: &Found) -> Option<Rect> {
    let src = ffi::obs_sceneitem_get_source(f.item);
    let (iw, ih) = (ffi::obs_source_get_width(src) as f32, ffi::obs_source_get_height(src) as f32);
    if iw <= 0.0 || ih <= 0.0 {
        return None;
    }
    let t = read_transform(f);
    Some(Rect { x: t.x, y: t.y, w: iw * t.sx.abs(), h: ih * t.sy.abs() })
}

unsafe fn fix_layout(found: &[Found], cw: f32, ch: f32) {
    // 直す間にグループの原点が動いても、直さない人の見た目の位置が変わらないようにする
    let before: Vec<(&Found, Transform)> = found.iter().map(|f| (f, read_transform(f))).collect();
    let group = found.iter().map(|f| f.group).find(|g| !g.is_null()).unwrap_or(ptr::null_mut());
    let mut moved: Vec<(*mut obs_sceneitem_t, Transform)> = Vec::new();
    deferred(group, || fix_layout_inner(found, cw, ch, &mut moved));
    // 直した人は新しい位置のまま、それ以外は元の位置へ
    let keep: Vec<(&Found, Transform)> = before
        .into_iter()
        .map(|(f, t)| match moved.iter().find(|(i, _)| *i == f.item) { Some((_, w)) => (f, *w), None => (f, t) })
        .collect();
    restore_all(&keep);
    // 直した人の位置・大きさを保存に反映する
    if !moved.is_empty() {
        let p = plugin();
        for f in found {
            if moved.iter().any(|(i, _)| *i == f.item) {
                remember_transform(p, f, true);
            }
        }
        p.save_config();
    }
}

/// 保存済みの位置が無い新しい人を、入った順に「いちばん右の人の右隣」へ置く。
/// すでにいる人は動かさない。絵の大きさがまだ分からない人は、分かるまで待つ
unsafe fn place_pending(found: &[Found], cw: f32, ch: f32, moved: &mut Vec<(*mut obs_sceneitem_t, Transform)>) {
    let mut unplaced: Vec<String> = lock(&PENDING).clone();
    let order = unplaced.clone();
    for uid in order {
        let Some(f) = found.iter().find(|f| f.user_id == uid) else { continue };
        let src = ffi::obs_sceneitem_get_source(f.item);
        let size = (ffi::obs_source_get_width(src), ffi::obs_source_get_height(src));
        let Some(mut r) = item_rect(f) else { continue };
        let mut cur = read_transform(f);
        // Discordアイコンの人は、選んだ大きさ（大・中・小）にそろえてから置く
        if let Some(px) = avatar_px(plugin(), &uid) {
            if size.0 > 0 && size.1 > 0 {
                cur.sx = px / size.0 as f32;
                cur.sy = px / size.1 as f32;
                r = Rect { x: r.x, y: r.y, w: px, h: px };
            }
        }
        // まだ置いていない人（位置が仮の人）は、並べる基準にしない
        let others: Vec<Rect> = found
            .iter()
            .filter(|o| o.item != f.item && !unplaced.iter().any(|u| *u == o.user_id && *u != uid))
            .filter_map(|o| item_rect(o))
            .collect();
        unplaced.retain(|u| *u != uid);
        let pl = layout::plan_next(cw, ch, r.w, r.h, &others);
        let want = Transform { x: pl.x, y: pl.y, sx: cur.sx * pl.k, sy: cur.sy * pl.k };
        write_transform(f.item, f.group, &want);
        moved.retain(|(i, _)| *i != f.item);
        moved.push((f.item, want));
        {
            let mut checked = lock(&CHECKED);
            match checked.iter_mut().find(|(u, _)| *u == uid) {
                Some((_, s)) => *s = size,
                None => checked.push((uid.clone(), size)),
            }
        }
        lock(&PENDING).retain(|u| *u != uid);
        log_info(&format!("「{uid}」を入った順の場所に置きました"));
    }
}

/// 自動で動かすのは、保存のない新しい人の初回配置だけ。
/// 保存済みの人・すでに置かれている人の位置や大きさは、ここでは一切変えない
unsafe fn fix_layout_inner(found: &[Found], cw: f32, ch: f32, moved: &mut Vec<(*mut obs_sceneitem_t, Transform)>) {
    place_pending(found, cw, ch, moved);
    rescale_switched(found, moved);
}

/// 絵の元の大きさが変わった人（アイコン⇔キャラ絵の切り替えなど）の拡大率を直して、見た目の大きさを保つ。
/// 前の大きさが分かっている人だけ（初回・起動直後は大きさを覚えるだけで触らない）。
/// アイコンの大きさ（大・中・小）が決まっている人は、その大きさを優先する。左端と下端は保つ
unsafe fn rescale_switched(found: &[Found], moved: &mut Vec<(*mut obs_sceneitem_t, Transform)>) {
    for f in found {
        if f.user_id.is_empty() || lock(&PENDING).iter().any(|u| *u == f.user_id) {
            continue;
        }
        let src = ffi::obs_sceneitem_get_source(f.item);
        if src.is_null() {
            continue;
        }
        let size = (ffi::obs_source_get_width(src), ffi::obs_source_get_height(src));
        if size.0 == 0 || size.1 == 0 {
            continue;
        }
        let old = {
            let mut checked = lock(&CHECKED);
            match checked.iter_mut().find(|(u, _)| *u == f.user_id) {
                Some((_, s)) => std::mem::replace(s, size),
                None => {
                    checked.push((f.user_id.clone(), size));
                    drop(checked);
                    if tracked_kind(&f.user_id).is_none() {
                        let k = lock(&plugin().config).members.get(&f.user_id).map_or(ImageMode::Avatar, |m| m.image_mode);
                        set_tracked_kind(&f.user_id, k);
                    }
                    continue;
                }
            }
        };
        if moved.iter().any(|(i, _)| *i == f.item) {
            continue;
        }
        let cur = read_transform(f);
        let (cfg_kind, saved_new) = {
            let c = lock(&plugin().config);
            let k = c.members.get(&f.user_id).map_or(ImageMode::Avatar, |m| m.image_mode);
            (k, c.members.get(&f.user_id).and_then(|m| m.slot(k)))
        };
        let old_kind = tracked_kind(&f.user_id).unwrap_or(cfg_kind);
        let switched = old_kind != cfg_kind;
        // 切り替え前の種類の分を、動かす前に控える
        if switched && persist::is_valid(&cur) {
            lock(&plugin().config).members.entry(f.user_id.clone()).or_default().set_slot(old_kind, cur);
        }
        set_tracked_kind(&f.user_id, cfg_kind);
        let n = if switched { layout::switch_kind_transform(saved_new.as_ref(), old, size, &cur) } else { layout::rescale_on_source_change(old, size, &cur) };
        let Some(mut want) = n else { continue };
        if let Some(px) = avatar_px(plugin(), &f.user_id) {
            // アイコンの大きさ（大・中・小）の指定を優先する。左端と下端は切り替え先の見た目のまま
            let shown = Transform { sx: want.sx, sy: want.sy, ..want };
            want = layout::with_icon_px(&shown, size, px);
        }
        write_transform(f.item, f.group, &want);
        moved.push((f.item, want));
        log_info(&format!("「{}」の絵の大きさが変わったので、見た目の大きさを保つよう直しました", f.user_id));
    }
}
