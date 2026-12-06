//! 画像の読み込み。描画しやすいよう、RGBA・アルファ乗算済みにそろえる。

use std::io::Read;

pub struct Rgba {
    pub width: u32,
    pub height: u32,
    /// アルファ乗算済みの RGBA
    pub data: Vec<u8>,
}

const MAX_DOWNLOAD: u64 = 10 * 1024 * 1024;

fn finish(img: image::DynamicImage) -> Rgba {
    let mut rgba = img.to_rgba8();
    premultiply(&mut rgba);
    Rgba { width: rgba.width(), height: rgba.height(), data: rgba.into_raw() }
}

/// 画像ファイルを読む（GIFは最初の1枚）
pub fn load_file(path: &str) -> Result<Rgba, String> {
    let img = image::ImageReader::open(path)
        .map_err(|e| format!("{path} を開けません: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("{path} を読めません: {e}"))?
        .decode()
        .map_err(|e| format!("{path} は画像として読めません: {e}"))?;
    Ok(finish(img))
}

/// Discordアイコンを取ってきて丸く切り抜く
pub fn fetch_avatar(url: &str) -> Result<Rgba, String> {
    let resp = ureq::get(url)
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| format!("アイコンを取れません: {e}"))?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(MAX_DOWNLOAD)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("アイコンを受け取れません: {e}"))?;
    let img = image::load_from_memory(&bytes).map_err(|e| format!("アイコンを読めません: {e}"))?;
    let mut rgba = img.to_rgba8();
    circle_mask(&mut rgba);
    premultiply(&mut rgba);
    Ok(Rgba { width: rgba.width(), height: rgba.height(), data: rgba.into_raw() })
}

/// 内接する円の外を透明にする（縁は1ピクセル分なめらかに）
pub fn circle_mask(img: &mut image::RgbaImage) {
    let (w, h) = img.dimensions();
    let cx = w as f32 / 2.0;
    let cy = h as f32 / 2.0;
    let r = cx.min(cy);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let dx = x as f32 + 0.5 - cx;
        let dy = y as f32 + 0.5 - cy;
        let d = (dx * dx + dy * dy).sqrt();
        let cover = (r - d + 0.5).clamp(0.0, 1.0);
        px[3] = (px[3] as f32 * cover).round() as u8;
    }
}

pub fn premultiply(img: &mut image::RgbaImage) {
    for px in img.pixels_mut() {
        let a = px[3] as u16;
        for c in 0..3 {
            px[c] = ((px[c] as u16 * a + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_corners_transparent_center_opaque() {
        let mut img = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        circle_mask(&mut img);
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(63, 63)[3], 0);
        assert_eq!(img.get_pixel(32, 32)[3], 255);
    }

    #[test]
    fn premultiply_halves() {
        let mut img = image::RgbaImage::from_pixel(1, 1, image::Rgba([200, 100, 0, 128]));
        premultiply(&mut img);
        assert_eq!(img.get_pixel(0, 0).0, [100, 50, 0, 128]);
    }

    #[test]
    fn load_png_file() {
        let path = std::env::temp_dir().join(format!("dvo-img-test-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])).save(&path).unwrap();
        let r = load_file(path.to_str().unwrap()).unwrap();
        assert_eq!((r.width, r.height, r.data.len()), (3, 2, 24));
        let _ = std::fs::remove_file(path);
        assert!(load_file("存在しない.png").is_err());
    }
}
