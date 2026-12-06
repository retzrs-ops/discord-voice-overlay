//! ユーザーIDごとの画像・演出・配置の設定。`%APPDATA%\DiscordVoiceOverlay\members.json` に保存する。
//! 参加者のソースは退室で消すので、再参加時の復元はこのファイルから行う。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ImageMode {
    /// Discordアイコン（丸く切り抜く）
    #[default]
    Avatar,
    /// 画像ファイル（黙っている時・喋っている時）
    Files,
}

impl ImageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ImageMode::Avatar => "avatar",
            ImageMode::Files => "files",
        }
    }
    pub fn parse(s: &str) -> Self {
        if s == "files" { ImageMode::Files } else { ImageMode::Avatar }
    }
}

/// 喋っている間のエフェクト（動き系と、縁取り・光る）。1つだけ選ぶ
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    None,
    /// 跳ねる
    #[default]
    Bounce,
    /// 揺れる
    Shake,
    /// ポップアップ（ふくらむ）
    Pop,
    /// 縁取り（白）
    Outline,
    /// 光る（白）
    Glow,
}

impl Effect {
    pub fn as_str(self) -> &'static str {
        match self {
            Effect::None => "none",
            Effect::Bounce => "bounce",
            Effect::Shake => "shake",
            Effect::Pop => "pop",
            Effect::Outline => "outline",
            Effect::Glow => "glow",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "bounce" => Effect::Bounce,
            "shake" => Effect::Shake,
            "pop" => Effect::Pop,
            "outline" => Effect::Outline,
            "glow" => Effect::Glow,
            _ => Effect::None,
        }
    }
    /// 縁取り・光る（強調シェーダーを使うもの）か
    pub fn is_emphasis(self) -> bool {
        matches!(self, Effect::Outline | Effect::Glow)
    }
}

pub const MIN_INTENSITY: i64 = 1;
pub const MAX_INTENSITY: i64 = 10;
pub const DEFAULT_INTENSITY: i64 = 5;

fn default_intensity() -> i64 {
    DEFAULT_INTENSITY
}

/// 強度（1〜10）を、初期値5を1.0とした倍率にする
pub fn intensity_scale(intensity: i64) -> f32 {
    intensity.clamp(MIN_INTENSITY, MAX_INTENSITY) as f32 / DEFAULT_INTENSITY as f32
}


#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MemberConfig {
    /// 最後に見た表示名（設定ファイルを読む人のための目印）
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub image_mode: ImageMode,
    #[serde(default)]
    pub img_silent: String,
    /// 喋っている時の絵（任意）。古い版の img_open を読み替える。img_closed は読み捨て
    #[serde(default, alias = "img_open")]
    pub img_talk: String,
    #[serde(default)]
    pub transform: Option<Transform>,
}

impl Default for MemberConfig {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            image_mode: ImageMode::Avatar,
            img_silent: String::new(),
            img_talk: String::new(),
            transform: None,
        }
    }
}

/// 表示の設定（全員共通。ドックで変える）
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct DisplaySettings {
    /// 喋っている間のエフェクト（1つだけ）
    #[serde(default)]
    pub effect: Effect,
    /// エフェクトの強さ（1〜10。既定5）
    #[serde(default = "default_intensity")]
    pub intensity: i64,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self { effect: Effect::default(), intensity: DEFAULT_INTENSITY }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AppConfig {
    /// 参加者を並べるシーンの名前。未設定なら最初に使った時の現在のシーン
    #[serde(default)]
    pub target_scene: Option<String>,
    /// 表示の設定（全員共通）
    #[serde(default)]
    pub display: DisplaySettings,
    #[serde(default)]
    pub members: BTreeMap<String, MemberConfig>,
}

impl AppConfig {
    pub fn default_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join(discord_voice::store::APP_DIR_NAME).join("members.json"))
    }

    /// 読めなければ空の設定（壊れたファイルは .broken として残す）
    pub fn load(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice(&data) {
                Ok(c) => c,
                Err(_) => {
                    let _ = std::fs::rename(path, path.with_extension("json.broken"));
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let data = serde_json::to_vec_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("dvo-config-test-{}", std::process::id()));
        let path = dir.join("members.json");
        let mut c = AppConfig { target_scene: Some("配信".into()), display: DisplaySettings { effect: Effect::Shake, ..Default::default() }, ..Default::default() };
        c.members.insert(
            "1".into(),
            MemberConfig { image_mode: ImageMode::Files, img_silent: r"C:\絵\黙り.png".into(), transform: Some(Transform { x: 1.0, y: 2.0, sx: 0.5, sy: 0.5 }), ..Default::default() },
        );
        c.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c);

        // 古い・欠けた項目は既定値で埋まる
        std::fs::write(&path, r#"{"members":{"2":{"display_name":"x"}}}"#).unwrap();
        let c2 = AppConfig::load(&path);
        assert_eq!(c2.display, DisplaySettings::default());
        assert_eq!(c2.display.effect, Effect::Bounce);

        // 壊れていたら空にして、元は残す
        std::fs::write(&path, "{壊れ").unwrap();
        assert_eq!(AppConfig::load(&path), AppConfig::default());
        assert!(path.with_extension("json.broken").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_img_open_becomes_talk_and_closed_dropped() {
        let dir = std::env::temp_dir().join(format!("dvo-config-test-old-{}", std::process::id()));
        let path = dir.join("members.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"display":{"flap_speed":5},"members":{"4":{"img_silent":"s.png","img_open":"o.png","img_closed":"c.png"}}}"#).unwrap();
        let c = AppConfig::load(&path);
        assert_eq!(c.members["4"].img_silent, "s.png");
        assert_eq!(c.members["4"].img_talk, "o.png");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn display_defaults_and_old_member_values_ignored() {
        let dir = std::env::temp_dir().join(format!("dvo-config-test-emph-{}", std::process::id()));
        let path = dir.join("members.json");
        // 表示の設定が無い古いファイル（参加者ごとの強調などは読み捨てる）
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"members":{"3":{"display_name":"y","motion":"zoom","emphasis":"glow"}}}"#).unwrap();
        let c = AppConfig::load(&path);
        assert_eq!(c.display, DisplaySettings::default());
        assert_eq!(c.display.effect, Effect::Bounce);
        assert_eq!(c.display.intensity, DEFAULT_INTENSITY);
        assert_eq!(c.members["3"].display_name, "y");

        // 知らない文字列は None、保存して読み直しても同じ
        assert_eq!(Effect::parse("bogus"), Effect::None);
        assert_eq!(Effect::parse("pop"), Effect::Pop);
        assert_eq!(Effect::parse(Effect::Glow.as_str()), Effect::Glow);
        assert_eq!(intensity_scale(5), 1.0);
        assert_eq!(intensity_scale(99), 2.0);
        let mut c2 = c.clone();
        c2.display.effect = Effect::Glow;
        c2.members.get_mut("3").unwrap().img_talk = "a.png".into();
        c2.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
