//! モジュールの入口（OBSが探す関数）と、プラグイン全体で共有する状態。

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use discord_voice::{CredentialStore, Status, VoiceEvent};

use crate::config::AppConfig;
use crate::ffi;
use crate::manager::{self, Manager};

pub struct Plugin {
    pub config_path: Option<PathBuf>,
    pub config: Mutex<AppConfig>,
    /// ユーザーID → いま喋っているか（Discordの知らせそのまま）
    pub talking: Mutex<HashMap<String, bool>>,
    pub manager: Mutex<Manager>,
    /// 画面スレッドで処理する出来事
    pub queue: Mutex<Vec<VoiceEvent>>,
    pub discord: Mutex<Option<discord_voice::Handle>>,
    pub alive: AtomicBool,
}

static PLUGIN: OnceLock<Plugin> = OnceLock::new();

pub fn plugin() -> &'static Plugin {
    PLUGIN.get_or_init(|| {
        let config_path = AppConfig::default_path();
        let config = config_path.as_deref().map(AppConfig::load).unwrap_or_default();
        Plugin {
            config_path,
            config: Mutex::new(config),
            talking: Mutex::new(HashMap::new()),
            manager: Mutex::new(Manager::default()),
            queue: Mutex::new(Vec::new()),
            discord: Mutex::new(None),
            alive: AtomicBool::new(false),
        }
    })
}

/// 毒された（中でパニックした）ロックでも中身を使う
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Plugin {
    pub fn save_config(&self) {
        let Some(path) = &self.config_path else { return };
        if let Err(e) = lock(&self.config).save(path) {
            log_warn(&format!("設定を保存できません: {e}"));
        }
    }
}

// ---- ログ ----

fn blog(level: i32, msg: &str) {
    let text = CString::new(format!("[discord-voice-overlay] {msg}").replace('\0', "")).unwrap_or_default();
    unsafe { ffi::blog(level, c"%s".as_ptr(), text.as_ptr()) }
}
pub fn log_info(msg: &str) {
    blog(ffi::LOG_INFO, msg)
}
pub fn log_warn(msg: &str) {
    blog(ffi::LOG_WARNING, msg)
}

/// OBSから呼ばれる関数の中でパニックしてもOBSを落とさない
pub fn guard<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => Some(v),
        Err(e) => {
            let msg = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
            blog(ffi::LOG_ERROR, &format!("{what} で内部エラー: {msg}"));
            None
        }
    }
}

pub unsafe fn cstr_to_string(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

pub fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

// ---- Discordからの出来事（裏のスレッドで呼ばれる）----

fn on_voice_event(ev: VoiceEvent) {
    guard("on_voice_event", || {
        let p = plugin();
        match &ev {
            VoiceEvent::Status(s) => {
                let msg = match s {
                    Status::Connecting => "Discordに接続しています".to_string(),
                    Status::WaitingForApproval => "Discordアプリに許可の画面を出しました。「認証」を押してください".to_string(),
                    Status::Ready { me } => format!("Discordに接続しました（{}）", me.username),
                    Status::Disconnected { reason } => format!("Discordとの接続が切れました。つなぎ直します: {reason}"),
                    Status::Stopped { reason } => format!("Discord接続を止めました: {reason}"),
                };
                log_info(&msg);
                return;
            }
            VoiceEvent::SpeakingStart { user_id } => {
                lock(&p.talking).insert(user_id.clone(), true);
                return;
            }
            VoiceEvent::SpeakingStop { user_id } => {
                lock(&p.talking).insert(user_id.clone(), false);
                return;
            }
            VoiceEvent::ChannelChanged(_) => lock(&p.talking).clear(),
            VoiceEvent::MemberLeft { user_id } => {
                lock(&p.talking).remove(user_id);
            }
            _ => {}
        }
        if !p.alive.load(Ordering::SeqCst) {
            return;
        }
        lock(&p.queue).push(ev);
        unsafe { ffi::obs_queue_task(ffi::OBS_TASK_UI, manager::process_queue, std::ptr::null_mut(), false) };
    });
}

// ---- OBSが探す関数 ----

static mut MODULE: *mut c_void = std::ptr::null_mut();

#[no_mangle]
pub unsafe extern "C" fn obs_module_set_pointer(module: *mut c_void) {
    MODULE = module;
}

#[no_mangle]
pub unsafe extern "C" fn obs_current_module() -> *mut c_void {
    MODULE
}

/// このプラグインが前提とする libobs の版（30.0.0）。これより新しいOBSで動く
#[no_mangle]
pub extern "C" fn obs_module_ver() -> u32 {
    30 << 24
}

#[no_mangle]
pub extern "C" fn obs_module_name() -> *const c_char {
    c"Discordボイスオーバーレイ".as_ptr()
}

#[no_mangle]
pub extern "C" fn obs_module_description() -> *const c_char {
    c"DiscordのVC参加者を表示し、喋っている間だけキャラを動かします".as_ptr()
}

#[no_mangle]
pub extern "C" fn obs_module_load() -> bool {
    guard("obs_module_load", || {
        let p = plugin();
        p.alive.store(true, Ordering::SeqCst);
        unsafe {
            crate::source::register();
            ffi::obs_frontend_add_event_callback(manager::on_frontend_event, std::ptr::null_mut());
        }
        match CredentialStore::default_location() {
            Ok(store) => {
                if matches!(store.load(), Ok(None)) {
                    log_warn("Client ID と Client Secret が未設定です（設定画面は手順4で作る予定。いまは rpc-log で設定してください）");
                }
                *lock(&p.discord) = Some(discord_voice::spawn(store, on_voice_event));
            }
            Err(e) => log_warn(&format!("保存場所が分かりません: {e}")),
        }
        log_info(&format!("読み込みました（版 {}）", env!("CARGO_PKG_VERSION")));
        true
    })
    .unwrap_or(false)
}

#[no_mangle]
pub extern "C" fn obs_module_unload() {
    guard("obs_module_unload", || {
        let p = plugin();
        p.alive.store(false, Ordering::SeqCst);
        unsafe { ffi::obs_frontend_remove_event_callback(manager::on_frontend_event, std::ptr::null_mut()) };
        // 捨てると接続スレッドの終わりを待つ
        let handle = lock(&p.discord).take();
        drop(handle);
        unsafe { crate::source::destroy_effect() };
    });
}
