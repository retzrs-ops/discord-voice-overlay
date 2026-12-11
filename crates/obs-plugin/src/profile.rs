//! プロファイル（いまの設定一式を、ファイルに書き出す・読み込む・初期化する）。OBSに依存しない純粋な部分。
//!
//! 入れるもの：表示設定・一括／個別のモード・参加者ごとの設定（画像の種類・絵のファイル・個別の上書き・種類ごとの位置と大きさ）。
//! 入れないもの：並べるシーン名（環境で変わる）、接続の情報（Client ID・Secret・トークン。ここでは一切扱わない）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::config::{AppConfig, DisplayMode, DisplaySettings, ImageMode, MemberConfig};
use crate::persist;

/// いまの形式の版番号
pub const FORMAT_VERSION: u32 = 1;
/// 他のJSONと取り違えないための目印
pub const APP_NAME: &str = "discord-voice-overlay";
/// 保存ダイアログの既定の名前
pub const DEFAULT_FILE_NAME: &str = "ボイスオーバーレイ設定.dvoprofile.json";
/// これより大きいファイルは読まない（誤って別のファイルを選んだ時の用心）
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Profile {
    pub format_version: u32,
    pub app: String,
    pub display: DisplaySettings,
    pub display_mode: DisplayMode,
    /// Discord のユーザーID → 設定
    pub members: BTreeMap<String, MemberConfig>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// 読めない形式・壊れている
    Unreadable,
    /// 新しい版のソフトで作られたファイル
    TooNew(u32),
}

impl ProfileError {
    /// 利用者に見せる文
    pub fn message(&self) -> String {
        match self {
            ProfileError::Unreadable => "このファイルは読み込めません".to_string(),
            ProfileError::TooNew(_) => "このファイルは、もっと新しい版で作られたため読み込めません。ソフトを新しくしてからお試しください".to_string(),
        }
    }
}

impl Profile {
    /// いまの設定から作る（シーン名は入れない）
    pub fn from_config(c: &AppConfig) -> Self {
        Profile { format_version: FORMAT_VERSION, app: APP_NAME.to_string(), display: c.display.clone(), display_mode: c.display_mode, members: c.members.clone() }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// 文字列から読む。形式が違う・壊れている・版が新しすぎる時は Err（何も変えない）
    pub fn parse(data: &[u8]) -> Result<Profile, ProfileError> {
        let v: serde_json::Value = serde_json::from_slice(data).map_err(|_| ProfileError::Unreadable)?;
        let obj = v.as_object().ok_or(ProfileError::Unreadable)?;
        if obj.get("app").and_then(|a| a.as_str()) != Some(APP_NAME) {
            return Err(ProfileError::Unreadable);
        }
        let ver = obj.get("format_version").and_then(|n| n.as_u64()).ok_or(ProfileError::Unreadable)?;
        if ver == 0 {
            return Err(ProfileError::Unreadable);
        }
        if ver > u64::from(FORMAT_VERSION) {
            return Err(ProfileError::TooNew(ver.min(u64::from(u32::MAX)) as u32));
        }
        // 版1の読み方。足りない項目は既定値、壊れた値は各項目の読み込みが丸める
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            display: DisplaySettings,
            #[serde(default, deserialize_with = "lenient_mode")]
            display_mode: DisplayMode,
            #[serde(default)]
            members: BTreeMap<String, MemberConfig>,
        }
        fn lenient_mode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<DisplayMode, D::Error> {
            let v = serde_json::Value::deserialize(d)?;
            Ok(serde_json::from_value(v).unwrap_or_default())
        }
        let raw: Raw = serde_json::from_value(v).map_err(|_| ProfileError::Unreadable)?;
        let mut members = BTreeMap::new();
        for (id, mut m) in raw.members {
            if id.trim().is_empty() {
                continue;
            }
            // 使えない位置・拡大率（0 や数でない値）は捨てる
            for t in [&mut m.transform, &mut m.transform_avatar, &mut m.transform_files] {
                if t.as_ref().is_some_and(|x| !persist::is_valid(x)) {
                    *t = None;
                }
            }
            members.insert(id, m);
        }
        Ok(Profile { format_version: FORMAT_VERSION, app: APP_NAME.to_string(), display: raw.display, display_mode: raw.display_mode, members })
    }

    /// ファイルから読む（大きすぎるものは読まない）
    pub fn load(path: &Path) -> Result<Profile, ProfileError> {
        let meta = std::fs::metadata(path).map_err(|_| ProfileError::Unreadable)?;
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            return Err(ProfileError::Unreadable);
        }
        let data = std::fs::read(path).map_err(|_| ProfileError::Unreadable)?;
        Self::parse(&data)
    }

    /// ファイルに書く（一度別の名前で書いてから置き換える）
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        std::fs::write(&tmp, self.to_json())?;
        std::fs::rename(&tmp, path)
    }

    /// 設定に反映する（表示設定・モード・参加者ごとの設定を置き換える。シーン名はそのまま）。
    /// 画像ファイルがこの PC に無い人は、画像の種類を Discord アイコンに戻す。戻した人数を返す。
    /// `exists` はファイルがあるかを調べる関数（試験で差し替えられるようにしてある）
    pub fn apply_to(&self, c: &mut AppConfig, exists: impl Fn(&str) -> bool) -> usize {
        c.display = self.display.clone();
        c.display_mode = self.display_mode;
        c.members = self.members.clone();
        let mut missing = 0;
        for m in c.members.values_mut() {
            if m.image_mode == ImageMode::Files {
                let lost = [&m.img_silent, &m.img_talk].iter().any(|p| !p.is_empty() && !exists(p));
                if lost {
                    m.image_mode = ImageMode::Avatar;
                    missing += 1;
                }
            }
        }
        missing
    }
}

/// 初期化：表示設定を既定値、モードを一括、参加者ごとの設定をすべて消す（シーン名・接続の情報はそのまま）
pub fn reset_config(c: &mut AppConfig) {
    c.display = DisplaySettings::default();
    c.display_mode = DisplayMode::Shared;
    c.members.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Effect, IconSize, NameMode, Transform};

    fn sample() -> AppConfig {
        let mut c = AppConfig { target_scene: Some("配信".into()), display_mode: DisplayMode::Individual, ..Default::default() };
        c.display.effect = Effect::Glow;
        c.display.effect_color = "#FF8800".into();
        c.display.flip_h = true;
        c.display.icon_size = IconSize::Medium;
        c.display.name_mode = NameMode::Free;
        c.display.name_dx = -20;
        let t = |x| Transform { x, y: 2.0, sx: 0.5, sy: 0.5 };
        let mut m = MemberConfig { image_mode: ImageMode::Files, img_silent: "C:\\絵\\a.png".into(), img_talk: "C:\\絵\\b.png".into(), transform_avatar: Some(t(1.0)), transform_files: Some(t(9.0)), transform: Some(t(9.0)), ..Default::default() };
        m.display_override = Some(DisplaySettings { flip_h: true, ..Default::default() });
        c.members.insert("111".into(), m);
        c.members.insert("222".into(), MemberConfig::default());
        c
    }

    #[test]
    fn roundtrip_via_file_and_no_scene_or_secrets() {
        let dir = std::env::temp_dir().join(format!("dvo-profile-test-{}", std::process::id()));
        let path = dir.join(DEFAULT_FILE_NAME);
        let c = sample();
        let p = Profile::from_config(&c);
        p.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"format_version\": 1"));
        assert!(!text.contains("配信"), "シーン名は入れない");
        for w in ["client", "secret", "token", "credentials"] {
            assert!(!text.to_lowercase().contains(w), "{w}");
        }
        assert_eq!(Profile::load(&path).unwrap(), p);
        // 反映：シーン名は残り、中身が置き換わる
        let mut target = AppConfig { target_scene: Some("別のシーン".into()), ..Default::default() };
        target.members.insert("999".into(), MemberConfig::default());
        assert_eq!(p.apply_to(&mut target, |_| true), 0);
        assert_eq!(target.target_scene.as_deref(), Some("別のシーン"));
        assert_eq!(target.display, c.display);
        assert_eq!(target.display_mode, DisplayMode::Individual);
        assert_eq!(target.members, c.members);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_bad_files_and_handles_versions() {
        assert_eq!(Profile::parse(b"{broken"), Err(ProfileError::Unreadable));
        assert_eq!(Profile::parse(b"[1,2]"), Err(ProfileError::Unreadable));
        // 設定ファイルそのもの（目印なし）は受け付けない
        assert_eq!(Profile::parse(br#"{"display":{},"members":{}}"#), Err(ProfileError::Unreadable));
        assert_eq!(Profile::parse(br#"{"app":"discord-voice-overlay"}"#), Err(ProfileError::Unreadable));
        assert_eq!(Profile::parse(br#"{"app":"discord-voice-overlay","format_version":0}"#), Err(ProfileError::Unreadable));
        assert_eq!(Profile::parse(br#"{"app":"other","format_version":1}"#), Err(ProfileError::Unreadable));
        assert_eq!(Profile::parse(br#"{"app":"discord-voice-overlay","format_version":"1"}"#), Err(ProfileError::Unreadable));
        assert_eq!(Profile::parse(br#"{"app":"discord-voice-overlay","format_version":2}"#), Err(ProfileError::TooNew(2)));
        // members の型が違えば読めない
        assert_eq!(Profile::parse(br#"{"app":"discord-voice-overlay","format_version":1,"members":5}"#), Err(ProfileError::Unreadable));
        // 最小の正しいファイル：足りない項目は既定値
        let p = Profile::parse(br#"{"app":"discord-voice-overlay","format_version":1}"#).unwrap();
        assert_eq!(p.display, DisplaySettings::default());
        assert_eq!(p.display_mode, DisplayMode::Shared);
        assert!(p.members.is_empty());
        // 未知の項目は無視、使えない位置は捨て、空のIDは読み飛ばす、知らないモードは一括
        let p = Profile::parse(
            br#"{"app":"discord-voice-overlay","format_version":1,"extra":1,"display_mode":"zzz","members":{"":{},"7":{"transform_avatar":{"x":1,"y":1,"sx":0,"sy":1},"transform_files":{"x":1,"y":2,"sx":1,"sy":1}}}}"#,
        )
        .unwrap();
        assert_eq!(p.display_mode, DisplayMode::Shared);
        assert_eq!(p.members.len(), 1);
        assert!(p.members["7"].transform_avatar.is_none() && p.members["7"].transform_files.is_some());
        // 大きすぎるファイルは読まない・存在しないファイルは読めない
        assert_eq!(Profile::load(Path::new("Z:/no/such/file.json")), Err(ProfileError::Unreadable));
        assert!(!ProfileError::Unreadable.message().is_empty());
    }

    #[test]
    fn missing_pictures_fall_back_to_avatar_and_reset_clears() {
        let mut c = sample();
        c.members.insert("333".into(), MemberConfig { image_mode: ImageMode::Files, img_silent: "ok.png".into(), ..Default::default() });
        let p = Profile::from_config(&c);
        let mut t = AppConfig::default();
        // ok.png だけある PC：111 は戻り、333 は残る
        assert_eq!(p.apply_to(&mut t, |f| f == "ok.png"), 1);
        assert_eq!(t.members["111"].image_mode, ImageMode::Avatar);
        assert_eq!(t.members["111"].img_silent, "C:\\絵\\a.png", "場所は残す");
        assert!(t.members["111"].transform_files.is_some(), "種類ごとの位置も残す");
        assert_eq!(t.members["333"].image_mode, ImageMode::Files);
        // 初期化
        let mut r = c.clone();
        reset_config(&mut r);
        assert_eq!(r.display, DisplaySettings::default());
        assert_eq!(r.display_mode, DisplayMode::Shared);
        assert!(r.members.is_empty());
        assert_eq!(r.target_scene.as_deref(), Some("配信"));
    }
}
