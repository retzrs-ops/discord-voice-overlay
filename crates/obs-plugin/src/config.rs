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

/// Discordアイコンの大きさ（全員共通）。画像ファイルの人には効かない
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconSize {
    Large,
    Medium,
    Small,
    /// そのまま（大きさを変えない）
    #[default]
    Keep,
}

impl IconSize {
    pub fn as_str(self) -> &'static str {
        match self {
            IconSize::Large => "large",
            IconSize::Medium => "medium",
            IconSize::Small => "small",
            IconSize::Keep => "keep",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "large" => IconSize::Large,
            "medium" => IconSize::Medium,
            "small" => IconSize::Small,
            _ => IconSize::Keep,
        }
    }
}

/// 名前の表示位置（全員共通）
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum NameMode {
    None,
    /// 絵の下
    #[default]
    Below,
    /// 絵の上
    Above,
    /// 自由（絵の左上からのずれで決める）
    Free,
}

impl NameMode {
    pub fn as_str(self) -> &'static str {
        match self {
            NameMode::None => "none",
            NameMode::Below => "below",
            NameMode::Above => "above",
            NameMode::Free => "free",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "none" => NameMode::None,
            "above" => NameMode::Above,
            "free" => NameMode::Free,
            _ => NameMode::Below,
        }
    }
}

/// 名前の文字の大きさ（絵の幅に対する割合、%）の範囲と既定
pub const MIN_NAME_SIZE: i64 = 5;
pub const MAX_NAME_SIZE: i64 = 40;
pub const DEFAULT_NAME_SIZE: i64 = 15;

/// 名前の文字の大きさ（%）を読む。数値は範囲に収める。
/// 古い設定の「small・medium・large」は 10・15・22 に読み替え、知らない値は既定
pub fn parse_name_size(v: &serde_json::Value) -> i64 {
    match v {
        serde_json::Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.round() as i64))
            .map(|x| x.clamp(MIN_NAME_SIZE, MAX_NAME_SIZE))
            .unwrap_or(DEFAULT_NAME_SIZE),
        serde_json::Value::String(s) => match s.as_str() {
            "small" => 10,
            "medium" => 15,
            "large" => 22,
            _ => DEFAULT_NAME_SIZE,
        },
        _ => DEFAULT_NAME_SIZE,
    }
}

fn lenient_name_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(parse_name_size(&v))
}

/// 名前の縁取りの太さ（px。0 で縁取りなし）の範囲と既定
pub const MAX_NAME_OUTLINE: i64 = 10;
pub const DEFAULT_NAME_OUTLINE: i64 = 3;
pub const DEFAULT_NAME_COLOR: &str = "#FFFFFF";
pub const DEFAULT_NAME_OUTLINE_COLOR: &str = "#000000";

/// "#RRGGBB"（大文字小文字どちらでも）だけを受け付け、大文字にそろえて返す。不正なら None
pub fn normalize_color(s: &str) -> Option<String> {
    let t = s.trim();
    let h = t.strip_prefix('#')?;
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", h.to_ascii_uppercase()))
    } else {
        None
    }
}

fn lenient_color<'de, D: serde::Deserializer<'de>>(d: D, default: &str) -> Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().and_then(normalize_color).unwrap_or_else(|| default.to_string()))
}
fn lenient_name_color<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    lenient_color(d, DEFAULT_NAME_COLOR)
}
fn lenient_name_outline_color<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    lenient_color(d, DEFAULT_NAME_OUTLINE_COLOR)
}
fn lenient_name_outline<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_i64().map(|x| x.clamp(0, MAX_NAME_OUTLINE)).unwrap_or(DEFAULT_NAME_OUTLINE))
}
fn default_name_color() -> String {
    DEFAULT_NAME_COLOR.to_string()
}
fn default_name_outline_color() -> String {
    DEFAULT_NAME_OUTLINE_COLOR.to_string()
}
fn default_name_outline() -> i64 {
    DEFAULT_NAME_OUTLINE
}

fn default_name_size() -> i64 {
    DEFAULT_NAME_SIZE
}

/// 名前の左右の位置（絵の幅の中で）
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum NameAlign {
    Left,
    #[default]
    Center,
    Right,
}

impl NameAlign {
    pub fn as_str(self) -> &'static str {
        match self {
            NameAlign::Left => "left",
            NameAlign::Center => "center",
            NameAlign::Right => "right",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "left" => NameAlign::Left,
            "right" => NameAlign::Right,
            _ => NameAlign::Center,
        }
    }
}

pub const MAX_NAME_GAP: i64 = 200;
pub const MAX_NAME_OFFSET: i64 = 3000;
pub const DEFAULT_NAME_GAP: i64 = 4;

fn lenient_enum<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

fn default_name_gap() -> i64 {
    DEFAULT_NAME_GAP
}

pub const MIN_INTENSITY: i64 = 1;
pub const MAX_INTENSITY: i64 = 20;
pub const DEFAULT_INTENSITY: i64 = 10;

fn default_intensity() -> i64 {
    DEFAULT_INTENSITY
}

/// 読み込んだ強さを範囲内に丸める。数でなければ既定値
fn lenient_intensity<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_i64().map(|x| x.clamp(MIN_INTENSITY, MAX_INTENSITY)).unwrap_or(DEFAULT_INTENSITY))
}

/// 動き（跳ねる・揺れる・拡大）の強さの倍率。既定値を1.0とし、最大は2.0
pub fn intensity_scale(intensity: i64) -> f32 {
    intensity.clamp(MIN_INTENSITY, MAX_INTENSITY) as f32 / DEFAULT_INTENSITY as f32
}

/// 縁取り・光るの幅（px）。強さ1つぶんが2.4px（既定10で24px、最大20で48px）
pub fn emphasis_width(intensity: i64) -> f32 {
    intensity.clamp(MIN_INTENSITY, MAX_INTENSITY) as f32 * 2.4
}

/// 光る時の明るさの倍率（0.5＋強さ×0.05。既定10で1.0、最大20で1.5。シェーダー側で 1 に収める）
pub fn glow_gain(intensity: i64) -> f32 {
    0.5 + 0.05 * intensity.clamp(MIN_INTENSITY, MAX_INTENSITY) as f32
}

pub const DEFAULT_EFFECT_COLOR: &str = "#FFFFFF";

/// "#RRGGBB" を、OBS の描画（sRGB 書き込み）用の線形の色（0〜1）にする。不正なら白
pub fn effect_color_linear(color: &str) -> [f32; 3] {
    let h = normalize_color(color).unwrap_or_else(|| DEFAULT_EFFECT_COLOR.to_string());
    let ch = |i: usize| {
        let v = u8::from_str_radix(&h[1 + i * 2..3 + i * 2], 16).unwrap_or(255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    [ch(0), ch(1), ch(2)]
}

fn default_effect_color() -> String {
    DEFAULT_EFFECT_COLOR.to_string()
}
fn lenient_effect_color<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    lenient_color(d, DEFAULT_EFFECT_COLOR)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
}

/// 画面に表示される大きさ（絵の大きさ × 拡大率）。入った順に並べる時の目安に使う
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

/// 読めない古い形式・壊れた値は無視する（None にする）
fn lenient_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Size>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Option<Size>>(v).ok().flatten().filter(|s| s.w.is_finite() && s.h.is_finite() && s.w > 0.0 && s.h > 0.0))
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
    /// 種類ごとの位置・拡大率（切り替えで戻す用。古い設定には無い＝None。古い `transform` はいまの種類の分として扱う）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform_avatar: Option<Transform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform_files: Option<Transform>,
    /// 表示の幅・高さ（まだ分からない・古い形式なら None）
    #[serde(default, deserialize_with = "lenient_size", skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    /// この人だけの表示の設定（個別モードで編集した時に初めてできる。無ければ共通設定を使う）
    #[serde(default, deserialize_with = "lenient_override", skip_serializing_if = "Option::is_none")]
    pub display_override: Option<DisplaySettings>,
}

/// 読めない値は無視する（None にする）
fn lenient_override<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<DisplaySettings>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Option<DisplaySettings>>(v).ok().flatten())
}

/// 表示の設定の使い方：みんな共通か、ひとりずつ個別か
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    /// みんな一括（共通設定を全員に使う）
    #[default]
    Shared,
    /// ひとりずつ個別（上書きのある人はその値、無い人は共通設定）
    Individual,
}

impl DisplayMode {
    pub fn as_str(self) -> &'static str {
        match self {
            DisplayMode::Shared => "shared",
            DisplayMode::Individual => "individual",
        }
    }
    pub fn parse(s: &str) -> Self {
        if s == "individual" { DisplayMode::Individual } else { DisplayMode::Shared }
    }
}

impl Default for MemberConfig {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            image_mode: ImageMode::Avatar,
            img_silent: String::new(),
            img_talk: String::new(),
            transform: None,
            transform_avatar: None,
            transform_files: None,
            size: None,
            display_override: None,
        }
    }
}

impl MemberConfig {
    /// 種類ごとの保存済みの位置・拡大率
    pub fn slot(&self, k: ImageMode) -> Option<Transform> {
        match k {
            ImageMode::Avatar => self.transform_avatar,
            ImageMode::Files => self.transform_files,
        }
    }

    /// 種類ごとの位置・拡大率を書く
    pub fn set_slot(&mut self, k: ImageMode, t: Transform) {
        match k {
            ImageMode::Avatar => self.transform_avatar = Some(t),
            ImageMode::Files => self.transform_files = Some(t),
        }
    }
}

/// 表示の設定（全員共通。ドックで変える）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DisplaySettings {
    /// 喋っている間のエフェクト（1つだけ）
    #[serde(default)]
    pub effect: Effect,
    /// エフェクトの強さ（1〜20。既定10）
    #[serde(default = "default_intensity", deserialize_with = "lenient_intensity")]
    pub intensity: i64,
    /// 縁取り・光るの色（"#RRGGBB"。既定は白）
    #[serde(default = "default_effect_color", deserialize_with = "lenient_effect_color")]
    pub effect_color: String,
    /// Discordアイコンの大きさ（大・中・小・そのまま）。知らない値は「そのまま」
    #[serde(default, deserialize_with = "lenient_icon_size")]
    pub icon_size: IconSize,
    /// アイコンと絵を左右反転する（古い設定は false）
    #[serde(default)]
    pub flip_h: bool,
    /// 名前の表示（なし・絵の下・絵の上・自由）
    #[serde(default, deserialize_with = "lenient_enum")]
    pub name_mode: NameMode,
    /// 名前の文字の大きさ（絵の幅に対する割合、%）
    #[serde(default = "default_name_size", deserialize_with = "lenient_name_size")]
    pub name_size: i64,
    /// 名前の文字の色（"#RRGGBB"）
    #[serde(default = "default_name_color", deserialize_with = "lenient_name_color")]
    pub name_color: String,
    /// 名前の縁取りの色（"#RRGGBB"）
    #[serde(default = "default_name_outline_color", deserialize_with = "lenient_name_outline_color")]
    pub name_outline_color: String,
    /// 名前の縁取りの太さ（px。0 で縁取りなし）
    #[serde(default = "default_name_outline", deserialize_with = "lenient_name_outline")]
    pub name_outline: i64,
    #[serde(default, deserialize_with = "lenient_enum")]
    pub name_align: NameAlign,
    /// 絵との間隔（px。「絵の下」「絵の上」の時）
    #[serde(default = "default_name_gap")]
    pub name_gap: i64,
    /// 「自由」の時の、絵の左上から名前の左上までのずれ（px。負も可）
    #[serde(default)]
    pub name_dx: i64,
    #[serde(default)]
    pub name_dy: i64,
}

fn lenient_icon_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<IconSize, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            effect: Effect::default(),
            intensity: DEFAULT_INTENSITY,
            effect_color: DEFAULT_EFFECT_COLOR.to_string(),
            icon_size: IconSize::default(),
            flip_h: false,
            name_mode: NameMode::default(),
            name_size: DEFAULT_NAME_SIZE,
            name_align: NameAlign::default(),
            name_color: DEFAULT_NAME_COLOR.to_string(),
            name_outline_color: DEFAULT_NAME_OUTLINE_COLOR.to_string(),
            name_outline: DEFAULT_NAME_OUTLINE,
            name_gap: DEFAULT_NAME_GAP,
            name_dx: 0,
            name_dy: 0,
        }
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
    /// 表示の設定の使い方（みんな一括／ひとりずつ個別）。知らない値は一括
    #[serde(default, deserialize_with = "lenient_enum")]
    pub display_mode: DisplayMode,
    #[serde(default)]
    pub members: BTreeMap<String, MemberConfig>,
}

impl AppConfig {
    /// その人に実際に使う表示の設定。一括モードなら共通設定、個別モードなら上書きがあればそれ、無ければ共通設定
    pub fn effective_display(&self, user_id: &str) -> &DisplaySettings {
        if self.display_mode == DisplayMode::Individual {
            if let Some(d) = self.members.get(user_id).and_then(|m| m.display_override.as_ref()) {
                return d;
            }
        }
        &self.display
    }

    /// 編集の対象の設定を書き換える。`user_id` が None なら共通設定。Some なら（個別モードの時だけ）その人の上書き
    /// （無ければ共通設定の値から作る）。書き換えられたら true
    pub fn edit_display(&mut self, user_id: Option<&str>, f: impl FnOnce(&mut DisplaySettings)) -> bool {
        match user_id {
            None => {
                f(&mut self.display);
                true
            }
            Some(id) if self.display_mode == DisplayMode::Individual && !id.is_empty() => {
                let base = self.display.clone();
                let m = self.members.entry(id.to_string()).or_default();
                f(m.display_override.get_or_insert(base));
                true
            }
            Some(_) => false,
        }
    }

    /// その人の上書きを消す（共通設定に戻す）。消せたら true
    pub fn reset_display_override(&mut self, user_id: &str) -> bool {
        self.members.get_mut(user_id).and_then(|m| m.display_override.take()).is_some()
    }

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
    fn old_member_json_without_slots_loads_and_slots_roundtrip() {
        let m: MemberConfig = serde_json::from_str(r#"{"image_mode":"files","transform":{"x":1.0,"y":2.0,"sx":0.5,"sy":0.5}}"#).unwrap();
        assert!(m.transform_avatar.is_none() && m.transform_files.is_none());
        let mut m = m;
        m.set_slot(ImageMode::Avatar, Transform { x: 3.0, y: 4.0, sx: 2.0, sy: 2.0 });
        let back: MemberConfig = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back.slot(ImageMode::Avatar).unwrap().sx, 2.0);
        assert!(back.slot(ImageMode::Files).is_none());
    }

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("dvo-config-test-{}", std::process::id()));
        let path = dir.join("members.json");
        let mut c = AppConfig { target_scene: Some("配信".into()), display: DisplaySettings { effect: Effect::Shake, ..Default::default() }, ..Default::default() };
        c.members.insert(
            "1".into(),
            MemberConfig { image_mode: ImageMode::Files, img_silent: r"C:\絵\黙り.png".into(), transform: Some(Transform { x: 1.0, y: 2.0, sx: 0.5, sy: 0.5 }), size: Some(Size { w: 120.0, h: 90.0 }), ..Default::default() },
        );
        c.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c);

        // 読めない形式の size は無視される
        std::fs::write(&path, r#"{"members":{"2":{"size":"bad","transform":{"x":1.0,"y":2.0,"sx":1.0,"sy":1.0}}}}"#).unwrap();
        let c3 = AppConfig::load(&path);
        assert_eq!(c3.members["2"].size, None);
        assert!(c3.members["2"].transform.is_some());

        // 古い・欠けた項目は既定値で埋まる
        std::fs::write(&path, r#"{"members":{"2":{"display_name":"x"}}}"#).unwrap();
        let c2 = AppConfig::load(&path);
        assert_eq!(c2.display, DisplaySettings::default());
        assert_eq!(c2.display.effect, Effect::Bounce);
        assert_eq!(c2.display.icon_size, IconSize::Keep);

        // アイコンの大きさは保存して読み直せる。知らない値は「そのまま」
        let mut c4 = AppConfig::default();
        c4.display.icon_size = IconSize::Medium;
        c4.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).display.icon_size, IconSize::Medium);
        std::fs::write(&path, r#"{"display":{"icon_size":"huge"}}"#).unwrap();
        assert_eq!(AppConfig::load(&path).display.icon_size, IconSize::Keep);
        assert_eq!(IconSize::parse(IconSize::Small.as_str()), IconSize::Small);

        // 名前の設定：既定は「絵の下・中央・中」、保存して読み直せる、知らない値は既定
        assert_eq!(c2.display.name_mode, NameMode::Below);
        assert_eq!(c2.display.name_size, 15);
        assert_eq!(c2.display.name_align, NameAlign::Center);
        let mut c5 = AppConfig::default();
        c5.display.name_mode = NameMode::Free;
        c5.display.name_dx = -30;
        c5.display.name_dy = 12;
        c5.display.name_align = NameAlign::Right;
        c5.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c5);
        std::fs::write(&path, r#"{"display":{"name_mode":"zzz","name_size":"zzz"}}"#).unwrap();
        assert_eq!(AppConfig::load(&path).display, DisplaySettings::default());

        // 文字の大きさ：古い小・中・大は 10・15・22 に読み替え、数値は 5〜40 に収める
        for (src, want) in [(r#""small""#, 10), (r#""medium""#, 15), (r#""large""#, 22), ("30", 30), ("1", 5), ("99", 40)] {
            std::fs::write(&path, format!(r#"{{"display":{{"name_size":{src}}}}}"#)).unwrap();
            assert_eq!(AppConfig::load(&path).display.name_size, want, "{src}");
        }
        // 色と縁取り：既定は白・黒・3px、保存して読み直せる、不正な値は既定、太さは 0〜10 に収める
        let dd = DisplaySettings::default();
        assert_eq!((dd.name_color.as_str(), dd.name_outline_color.as_str(), dd.name_outline), ("#FFFFFF", "#000000", 3));
        std::fs::write(&path, r##"{"display":{"name_color":"#ff8800","name_outline_color":"red","name_outline":99}}"##).unwrap();
        let l = AppConfig::load(&path).display;
        assert_eq!((l.name_color.as_str(), l.name_outline_color.as_str(), l.name_outline), ("#FF8800", "#000000", 10));
        std::fs::write(&path, r#"{"display":{"name_color":5,"name_outline":-4}}"#).unwrap();
        assert_eq!(AppConfig::load(&path).display.name_outline, 0);
        assert_eq!(AppConfig::load(&path).display.name_color, "#FFFFFF");
        assert_eq!(normalize_color(" #0a1B2c "), Some("#0A1B2C".to_string()));
        assert_eq!(normalize_color("#12345"), None);
        assert_eq!(normalize_color("#GGGGGG"), None);
        assert_eq!(normalize_color("123456"), None);
        let mut c7 = AppConfig::default();
        c7.display.name_color = "#123456".into();
        c7.display.name_outline_color = "#ABCDEF".into();
        c7.display.name_outline = 0;
        c7.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c7);
        let mut c6 = AppConfig::default();
        c6.display.name_size = 33;
        c6.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).display.name_size, 33);

        // 左右反転: 既定 false、古い設定は false、保存して読み直せる、個別設定にも持てる
        assert!(!DisplaySettings::default().flip_h);
        std::fs::write(&path, r#"{"display":{"effect":"bounce"}}"#).unwrap();
        assert!(!AppConfig::load(&path).display.flip_h);
        let mut cf = AppConfig::default();
        cf.display.flip_h = true;
        cf.save(&path).unwrap();
        assert!(AppConfig::load(&path).display.flip_h);
        let mut cf2 = AppConfig { display_mode: DisplayMode::Individual, ..Default::default() };
        cf2.members.entry("9".into()).or_default().display_override = Some(DisplaySettings { flip_h: true, ..Default::default() });
        cf2.save(&path).unwrap();
        let l2 = AppConfig::load(&path);
        assert!(!l2.display.flip_h && l2.effective_display("9").flip_h);

        // 壊れていたら空にして、元は残す
        std::fs::write(&path, "{壊れ").unwrap();
        assert_eq!(AppConfig::load(&path), AppConfig::default());
        assert!(path.with_extension("json.broken").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn effective_display_and_override_roundtrip() {
        let dir = std::env::temp_dir().join(format!("dvo-config-test-ovr-{}", std::process::id()));
        let path = dir.join("members.json");
        // 古いファイル：モードは一括、上書きなし
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"display":{"effect":"shake"},"members":{"1":{"display_name":"a"}}}"#).unwrap();
        let mut c = AppConfig::load(&path);
        assert_eq!(c.display_mode, DisplayMode::Shared);
        assert!(c.members["1"].display_override.is_none());
        assert_eq!(c.effective_display("1").effect, Effect::Shake);

        // 個別モードでの編集：初めての編集で上書きができ、共通設定の値から始まる
        assert!(!c.edit_display(Some("1"), |d| d.effect = Effect::Pop), "一括モードでは個別に書けない");
        c.display_mode = DisplayMode::Individual;
        c.display.name_size = 20;
        assert!(c.edit_display(Some("1"), |d| d.effect = Effect::Pop));
        let o = c.members["1"].display_override.clone().unwrap();
        assert_eq!((o.effect, o.name_size), (Effect::Pop, 20));
        assert_eq!(c.display.effect, Effect::Shake, "共通設定は変わらない");
        // 個別モード：上書きのある人はそれ、無い人・知らない人は共通設定
        assert_eq!(c.effective_display("1").effect, Effect::Pop);
        assert_eq!(c.effective_display("2").effect, Effect::Shake);
        // 一括モードに戻すと上書きは使わないが、残る
        c.display_mode = DisplayMode::Shared;
        assert_eq!(c.effective_display("1").effect, Effect::Shake);
        assert!(c.members["1"].display_override.is_some());
        // 保存して読み直せる
        c.display_mode = DisplayMode::Individual;
        c.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c);
        // 共通設定に戻す
        assert!(c.reset_display_override("1"));
        assert!(!c.reset_display_override("1"));
        assert_eq!(c.effective_display("1").effect, Effect::Shake);
        // 壊れた値は無視、知らないモードは一括
        std::fs::write(&path, r#"{"display_mode":"zzz","members":{"1":{"display_override":5}}}"#).unwrap();
        let c2 = AppConfig::load(&path);
        assert_eq!(c2.display_mode, DisplayMode::Shared);
        assert!(c2.members["1"].display_override.is_none());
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
        assert_eq!(intensity_scale(10), 1.0);
        assert_eq!(intensity_scale(99), 2.0);
        assert_eq!(intensity_scale(0), 0.1);
        assert_eq!((MIN_INTENSITY, MAX_INTENSITY, DEFAULT_INTENSITY), (1, 20, 10));
        assert!((emphasis_width(10) - 24.0).abs() < 1e-4 && (emphasis_width(20) - 48.0).abs() < 1e-4 && (emphasis_width(99) - 48.0).abs() < 1e-4);
        assert!((glow_gain(10) - 1.0).abs() < 1e-4 && (glow_gain(20) - 1.5).abs() < 1e-4);
        // 強さの読み込みは範囲に丸め、数でなければ既定値
        for (json, want) in [(r#"{"display":{"intensity":7}}"#, 7), (r#"{"display":{"intensity":99}}"#, 20), (r#"{"display":{"intensity":-3}}"#, 1), (r#"{"display":{"intensity":"x"}}"#, 10)] {
            std::fs::write(&path, json).unwrap();
            assert_eq!(AppConfig::load(&path).display.intensity, want);
        }
        // 強調の色：既定は白、正しい値は大文字にそろえ、不正は既定、古い設定は既定
        assert_eq!(DisplaySettings::default().effect_color, "#FFFFFF");
        std::fs::write(&path, r##"{"display":{"effect_color":"#ff8800"}}"##).unwrap();
        assert_eq!(AppConfig::load(&path).display.effect_color, "#FF8800");
        for bad in [r##""red""##, r##""#12345""##, "5", "null"] {
            std::fs::write(&path, format!(r#"{{"display":{{"effect_color":{bad}}}}}"#)).unwrap();
            assert_eq!(AppConfig::load(&path).display.effect_color, "#FFFFFF");
        }
        assert_eq!(effect_color_linear("#FFFFFF"), [1.0, 1.0, 1.0]);
        assert_eq!(effect_color_linear("#000000"), [0.0, 0.0, 0.0]);
        assert_eq!(effect_color_linear("bad"), [1.0, 1.0, 1.0]);
        assert!((effect_color_linear("#808080")[0] - 0.2158).abs() < 1e-3);
        let mut c2 = c.clone();
        c2.display.effect = Effect::Glow;
        c2.members.get_mut("3").unwrap().img_talk = "a.png".into();
        c2.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path), c2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
