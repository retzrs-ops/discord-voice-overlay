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

use crate::config::{ImageMode, Transform};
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
    user_id: String,
}

unsafe extern "C" fn collect_item(_scene: *mut obs_scene_t, item: *mut obs_sceneitem_t, param: *mut c_void) -> bool {
    let out = &mut *(param as *mut Vec<Found>);
    // グループの中のソースも探す（obs_scene_enum_items はトップの項目しか返さない）
    if ffi::obs_sceneitem_is_group(item) {
        let inner = ffi::obs_sceneitem_group_get_scene(item);
        if !inner.is_null() {
            ffi::obs_scene_enum_items(inner, collect_item, param);
        }
        return true;
    }
    let src = ffi::obs_sceneitem_get_source(item);
    if is_ours(src) {
        ffi::obs_sceneitem_addref(item);
        out.push(Found { item, user_id: source_user_id(src) });
    }
    true
}

unsafe fn items_in(scene: *mut obs_scene_t) -> Vec<Found> {
    let mut out = Vec::new();
    ffi::obs_scene_enum_items(scene, collect_item, &mut out as *mut _ as *mut c_void);
    out
}

unsafe extern "C" fn collect_in_scene(param: *mut c_void, scene_src: *mut obs_source_t) -> bool {
    let scene = ffi::obs_scene_from_source(scene_src);
    if !scene.is_null() {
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

unsafe fn release_all(found: Vec<Found>) {
    for f in found {
        ffi::obs_sceneitem_release(f.item);
    }
}

/// いまの項目の位置・拡大率を読む
unsafe fn read_transform(item: *mut obs_sceneitem_t) -> Transform {
    let mut pos = Vec2::default();
    let mut scale = Vec2::default();
    ffi::obs_sceneitem_get_pos(item, &mut pos);
    ffi::obs_sceneitem_get_scale(item, &mut scale);
    Transform { x: pos.x, y: pos.y, sx: scale.x, sy: scale.y }
}

/// 位置と拡大率を設定に覚える（保存まではしない）。
/// `overwrite` が false なら、すでに保存値がある人は上書きしない（前回から残ったソースの値は古いことがあるため）。
/// 絵の大きさがまだ 0 の読み込み途中や、不正な値も、保存値があれば上書きしない
unsafe fn remember_transform(p: &Plugin, f: &Found, overwrite: bool) {
    if f.user_id.is_empty() {
        return;
    }
    let now = read_transform(f.item);
    let src = ffi::obs_sceneitem_get_source(f.item);
    let loading = src.is_null() || ffi::obs_source_get_width(src) == 0 || ffi::obs_source_get_height(src) == 0;
    let mut c = lock(&p.config);
    let e = c.members.entry(f.user_id.clone()).or_default();
    if e.transform.is_some() && (!overwrite || loading) {
        return;
    }
    if persist::is_valid(&now) {
        e.transform = Some(now);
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
        let mut found: Vec<Found> = Vec::new();
        ffi::obs_enum_scenes(collect_in_scene, &mut found as *mut _ as *mut c_void);
        let mut any = false;
        {
            let mut c = lock(&p.config);
            for f in &found {
                if f.user_id.is_empty() {
                    continue;
                }
                let src = ffi::obs_sceneitem_get_source(f.item);
                if src.is_null() || ffi::obs_source_get_width(src) == 0 {
                    continue;
                }
                let now = read_transform(f.item);
                if !persist::is_valid(&now) {
                    continue;
                }
                let e = c.members.entry(f.user_id.clone()).or_default();
                if persist::differs(e.transform.as_ref(), &now) {
                    e.transform = Some(now);
                    any = true;
                }
            }
        }
        release_all(found);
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

/// 調べる用の裏スレッド（約1秒ごとに画面スレッドへ仕事を頼むだけ）。OBSを閉じる時に止めて待つ
static POLLER: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

pub fn start_poller() {
    let h = std::thread::spawn(|| {
        let mut waited = 0;
        while plugin().alive.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
            waited += 100;
            if waited >= POLL_INTERVAL_MS {
                waited = 0;
                unsafe { ffi::obs_queue_task(ffi::OBS_TASK_UI, poll_transforms, ptr::null_mut(), false) };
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
    let mut found = Vec::new();
    ffi::obs_enum_scenes(collect_in_scene, &mut found as *mut _ as *mut c_void);
    lock(&CHECKED).clear();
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
    let mut found: Vec<Found> = Vec::new();
    ffi::obs_enum_scenes(collect_in_scene, &mut found as *mut _ as *mut c_void);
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

    let mut shown = HashSet::new();
    let mut changed = false;
    for f in &found {
        let wanted = members.iter().any(|m| m.user_id == f.user_id);
        // いない人と、同じ人の2つ目以降は消す
        if !wanted || !shown.insert(f.user_id.clone()) {
            remember_transform(p, f, true);
            ffi::obs_sceneitem_remove(f.item);
            changed = true;
        }
    }
    release_all(found);

    for m in members.iter() {
        if !shown.contains(&m.user_id) {
            add_member(p, scene_src, scene, m);
            changed = true;
        }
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

unsafe fn add_member(p: &Plugin, scene_src: *mut obs_source_t, scene: *mut obs_scene_t, m: &Member) {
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
        return;
    }
    let group_scene = ensure_group(scene);
    let item = if group_scene.is_null() { ptr::null_mut() } else { ffi::obs_scene_add(group_scene, src) };
    ffi::obs_source_release(src);
    if item.is_null() {
        log_warn(&format!("「{name}」をシーンに置けませんでした"));
        return;
    }

    let t = cfg.transform.unwrap_or_else(|| {
        // 初めての人は、まず左下に置く（絵の大きさが分かったら check_layout が画面内に収める）
        let h = ffi::obs_source_get_height(scene_src) as f32;
        let s = if cfg.image_mode == ImageMode::Avatar { 0.6 } else { 1.0 };
        Transform { x: layout::LEFT_MARGIN, y: (h - layout::BOTTOM_MARGIN - 200.0 * s).max(0.0), sx: s, sy: s }
    });
    lock(&CHECKED).retain(|(u, _)| *u != m.user_id);
    ffi::obs_sceneitem_set_pos(item, &Vec2 { x: t.x, y: t.y });
    ffi::obs_sceneitem_set_scale(item, &Vec2 { x: t.sx, y: t.sy });
    log_info(&format!("「{name}」を追加しました"));
}

// ---- 絵を画面内に収める ----

/// 参加者ごとに、最後に枠内かどうかを調べた時の絵の大きさ（同じ大きさのうちは繰り返さない）
static CHECKED: Mutex<Vec<(String, (u32, u32))>> = Mutex::new(Vec::new());

/// 絵の大きさが決まった・変わった時に、画面スレッドで呼ぶ（source.rs から予約される）。
/// 画面内に収まっていない参加者だけを、縮めて左下に置き直す。収まっている人には触らない。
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

unsafe fn item_rect(item: *mut obs_sceneitem_t) -> Option<Rect> {
    let src = ffi::obs_sceneitem_get_source(item);
    let (iw, ih) = (ffi::obs_source_get_width(src) as f32, ffi::obs_source_get_height(src) as f32);
    if iw <= 0.0 || ih <= 0.0 {
        return None;
    }
    let mut pos = Vec2::default();
    let mut scale = Vec2::default();
    ffi::obs_sceneitem_get_pos(item, &mut pos);
    ffi::obs_sceneitem_get_scale(item, &mut scale);
    Some(Rect { x: pos.x, y: pos.y, w: iw * scale.x.abs(), h: ih * scale.y.abs() })
}

unsafe fn fix_layout(found: &[Found], cw: f32, ch: f32) {
    for f in found {
        let src = ffi::obs_sceneitem_get_source(f.item);
        let size = (ffi::obs_source_get_width(src), ffi::obs_source_get_height(src));
        if size.0 == 0 || size.1 == 0 {
            continue;
        }
        {
            let mut checked = lock(&CHECKED);
            match checked.iter_mut().find(|(u, _)| *u == f.user_id) {
                Some((_, s)) if *s == size => continue,
                Some((_, s)) => *s = size,
                None => checked.push((f.user_id.clone(), size)),
            }
        }
        let Some(r) = item_rect(f.item) else { continue };
        if layout::fits(&r, cw, ch) {
            continue;
        }
        // すでに枠内にいる他の人の範囲
        let others: Vec<Rect> = found
            .iter()
            .filter(|o| o.item != f.item)
            .filter_map(|o| item_rect(o.item))
            .filter(|o| layout::fits(o, cw, ch))
            .collect();
        let pl = layout::plan(cw, ch, r.w, r.h, &others);
        let mut scale = Vec2::default();
        ffi::obs_sceneitem_get_scale(f.item, &mut scale);
        ffi::obs_sceneitem_set_scale(f.item, &Vec2 { x: scale.x * pl.k, y: scale.y * pl.k });
        ffi::obs_sceneitem_set_pos(f.item, &Vec2 { x: pl.x, y: pl.y });
        log_info(&format!("「{}」の絵を画面内に収めました", f.user_id));
    }
}
