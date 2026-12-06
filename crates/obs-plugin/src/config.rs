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
    /// 画像ファイル（黙り・口開き・口閉じ）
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

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    None,
    /// 跳ねる
    #[default]
    Bounce,
    /// 揺れる
    Shake,
    /// 拡大
    Zoom,
}

impl Motion {
    pub fn as_str(self) -> &'static str {
        match self {
            Motion::None => "none",
            Motion::Bounce => "bounce",
            Motion::Shake => "shake",
            Motion::Zoom => "zoom",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "none" => Motion::None,
            "shake" => Motion::Shake,
            "zoom" => Motion::Zoom,
            _ => Motion::Bounce,
        }
    }
}

/// 喋っている間の強調
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Emphasis {
    None,
    /// 縁取り
    #[default]
    Outline,
    /// 光る
    Glow,
}

impl Emphasis {
    pub fn as_str(self) -> &'static str {
        match self {
            Emphasis::None => "none",
            Emphasis::Outline => "outline",
            Emphasis::Glow => "glow",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "outline" => Emphasis::Outline,
            "glow" => Emphasis::Glow,
            _ => Emphasis::None,
        }
    }
}

pub const DEFAULT_EMPHASIS_WIDTH: i64 = 6;
/// 0xAABBGGRR（OBSの色の形式）。白、不透明
pub const DEFAULT_EMPHASIS_COLOR: u32 = 0xFFFF_FFFF;

fn default_emphasis_width() -> i64 {
    DEFAULT_EMPHASIS_WIDTH
}

fn default_emphasis_color() -> u32 {
    DEFAULT_EMPHASIS_COLOR
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
}

pub const DEFAULT_FLAP_SPEED: i64 = 3;

fn default_flap() -> i64 {
    DEFAULT_FLAP_SPEED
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
    #[serde(default)]
    pub img_open: String,
    #[serde(default)]
    pub img_closed: String,
    /// 口パクの速さ 1（ゆっくり）〜 5（速い）
    #[serde(default = "default_flap")]
    pub flap_speed: i64,
    #[serde(default)]
    pub motion: Motion,
    /// 喋っている間の強調（縁取り・光る）
    #[serde(default)]
    pub emphasis: Emphasis,
    /// 強調の色（0xAABBGGRR）
    #[serde(default = "default_emphasis_color")]
    pub emphasis_color: u32,
    /// 強調の太さ（画素）
    #[serde(default = "default_emphasis_width")]
    pub emphasis_width: i64,
    #[serde(default)]
    pub transform: Option<Transform>,
}

impl Default for MemberConfig {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            image_mode: ImageMode::Avatar,
            img_silent: String::new(),
            img_open: String::new(),
            img_closed: String::new(),
            flap_speed: DEFAULT_FLAP_SPEED,
            motion: Motion::default(),
            emphasis: Emphasis::default(),
            emphasis_color: DEFAULT_EMPHASIS_COLOR,
            emphasis_width: DEFAULT_EMPHASIS_WIDTH,
            transform: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AppConfig {
    /// 参加者を並べるシーンの名前。未設定なら最初に使った時の現在のシーン
    #[serde(default)]
    pub target_scene: Option<String>,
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
        let mut c = AppConfig { target_scene: Some("配信".into()), ..Default::default() };
        c.members.insert(
            "1".into(),
            MemberConfig { image_mode: ImageMode::Files, img_silent: r"C:\絵\黙り.png".into(), motion: Motion::Shake, transform: Some(Transform { x: 1.0, y: 2.0, sx: 0.5, sy: 0.5 }), ..Default::default() },
        );
        c.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c);

        // 古い・欠けた項目は既定値で埋まる
        std::fs::write(&path, r#"{"members":{"2":{"display_name":"x"}}}"#).unwrap();
        let c2 = AppConfig::load(&path);
        assert_eq!(c2.members["2"].flap_speed, DEFAULT_FLAP_SPEED);
        assert_eq!(c2.members["2"].motion, Motion::Bounce);

        // 壊れていたら空にして、元は残す
        std::fs::write(&path, "{壊れ").unwrap();
        assert_eq!(AppConfig::load(&path), AppConfig::default());
        assert!(path.with_extension("json.broken").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_json_gets_emphasis_defaults() {
        let dir = std::env::temp_dir().join(format!("dvo-config-test-emph-{}", std::process::id()));
        let path = dir.join("members.json");
        // 強調の項目が無い古いファイル
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"members":{"3":{"display_name":"y","motion":"zoom"}}}"#).unwrap();
        let c = AppConfig::load(&path);
        let m = &c.members["3"];
        assert_eq!(m.emphasis, Emphasis::Outline);
        assert_eq!(m.emphasis_color, DEFAULT_EMPHASIS_COLOR);
        assert_eq!(m.emphasis_width, DEFAULT_EMPHASIS_WIDTH);
        assert_eq!(m.motion, Motion::Zoom);

        // 知らない文字列は None、保存して読み直しても同じ
        assert_eq!(Emphasis::parse("bogus"), Emphasis::None);
        assert_eq!(Emphasis::parse("glow"), Emphasis::Glow);
        assert_eq!(Emphasis::parse(Emphasis::None.as_str()), Emphasis::None);
        let mut c2 = c.clone();
        c2.members.get_mut("3").unwrap().emphasis = Emphasis::Glow;
        c2.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
