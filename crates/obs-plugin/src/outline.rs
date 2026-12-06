//! 絵の形からの「距離の地図」（距離場）を作る。縁取りや光る強調の下ごしらえ。
//!
//! 画像を読み込んだ時に一度だけ作り、太さを変えても作り直さない（描画側で値を読むだけ）。
//! 距離は厳密なユークリッド距離（Felzenszwalb–Huttenlocher の1次元変換を2回使う方法）で、画素数に比例する時間で求める。

/// 絵の周りに足す余白（画素）。太さの上限 40 px ＋ 光のぼかし分
pub const PAD: u32 = 48;

/// 保存する距離の上限（画素）。0.25px 刻みで 1 バイトに入れるため 63.75 で頭打ち
const MAX_DIST: f64 = 63.75;

/// 形の中とみなすアルファの下限（premultiplied RGBA のアルファ）
const INSIDE_ALPHA: u8 = 128;

/// 余白込みの距離場。1画素1バイト、値 = 距離 × 4（四捨五入、0〜255）。
/// 形の中は 0、形が無い（または遠すぎる）所は 255。
pub struct DistField {
    pub data: Vec<u8>,
    /// `w + 2 * PAD`
    pub width: u32,
    /// `h + 2 * PAD`
    pub height: u32,
}

/// `rgba`（premultiplied RGBA、4バイト/画素、幅 `w`・高さ `h`）から距離場を作る。
/// 元の絵は余白の内側の `(PAD, PAD)` から置かれる。
pub fn distance_field(rgba: &[u8], w: u32, h: u32) -> DistField {
    let width = w as usize + 2 * PAD as usize;
    let height = h as usize + 2 * PAD as usize;
    let pad = PAD as usize;

    // 形の中は 0、それ以外は無限大（2乗距離の初期値）
    let mut grid = vec![f64::INFINITY; width * height];
    for (i, px) in rgba.chunks_exact(4).take((w as usize) * (h as usize)).enumerate() {
        if px[3] >= INSIDE_ALPHA {
            let x = i % w as usize + pad;
            let y = i / w as usize + pad;
            grid[y * width + x] = 0.0;
        }
    }

    // 列ごとに縦方向、次に行ごとに横方向の1次元変換
    let mut col = vec![0.0f64; height];
    let mut row = vec![0.0f64; width];
    let mut work = Work::default();
    for x in 0..width {
        for y in 0..height {
            col[y] = grid[y * width + x];
        }
        edt_1d(&col, &mut row[..height], &mut work);
        for y in 0..height {
            grid[y * width + x] = row[y];
        }
    }
    for y in 0..height {
        edt_1d(&grid[y * width..(y + 1) * width], &mut row, &mut work);
        grid[y * width..(y + 1) * width].copy_from_slice(&row);
    }

    let data = grid
        .iter()
        .map(|&sq| {
            if !sq.is_finite() {
                255
            } else {
                let d = sq.sqrt().min(MAX_DIST);
                (d * 4.0).round() as u8
            }
        })
        .collect();

    DistField { data, width: width as u32, height: height as u32 }
}

#[derive(Default)]
struct Work {
    /// 包絡線に使う放物線の位置
    v: Vec<usize>,
    /// 放物線どうしの境目
    z: Vec<f64>,
}

/// 1次元の厳密な2乗距離変換。`f[q]` は「そこまでの2乗距離の基準値」（0 か 無限大）。
/// `out[q] = min_p (q - p)² + f[p]`。無限大の所は有限の所だけで包絡線を作る（無限大どうしの計算をしない）。
fn edt_1d(f: &[f64], out: &mut [f64], work: &mut Work) {
    let sites: Vec<usize> = (0..f.len()).filter(|&q| f[q].is_finite()).collect();
    if sites.is_empty() {
        out.iter_mut().for_each(|o| *o = f64::INFINITY);
        return;
    }
    work.v.clear();
    work.z.clear();
    work.v.push(sites[0]);
    work.z.push(f64::NEG_INFINITY);
    work.z.push(f64::INFINITY);
    let mut k = 0usize;
    for &q in &sites[1..] {
        let qf = q as f64;
        loop {
            let p = work.v[k];
            let pf = p as f64;
            let s = ((f[q] + qf * qf) - (f[p] + pf * pf)) / (2.0 * (qf - pf));
            if s <= work.z[k] {
                // 新しい放物線が古い境目を覆うので、古いものを捨てる
                work.v.pop();
                work.z.pop();
                k -= 1;
            } else {
                work.z[k + 1] = s;
                break;
            }
        }
        // 上の loop で捨てた後の末尾に積む（z の最後は無限大の番兵）
        work.v.push(q);
        work.z.push(f64::INFINITY);
        k += 1;
    }

    let mut k = 0usize;
    for (q, o) in out.iter_mut().enumerate().take(f.len()) {
        while work.z[k + 1] < q as f64 {
            k += 1;
        }
        let p = work.v[k];
        let d = q as f64 - p as f64;
        *o = d * d + f[p];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(df: &DistField, x: u32, y: u32) -> u8 {
        df.data[(y * df.width + x) as usize]
    }

    /// 画像の (x, y) 位置に不透明な画素を置いた RGBA を作る
    fn image(w: u32, h: u32, opaque: &[(u32, u32)]) -> Vec<u8> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for &(x, y) in opaque {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
        px
    }

    #[test]
    fn single_pixel() {
        // 5x5 の真ん中の1画素だけが形
        let df = distance_field(&image(5, 5, &[(2, 2)]), 5, 5);
        let c = PAD + 2;
        assert_eq!(at(&df, c, c), 0);
        assert_eq!(at(&df, c + 1, c), 4); // 距離 1 → 4
        assert_eq!(at(&df, c + 2, c), 8); // 距離 2 → 8
        assert_eq!(at(&df, c + 1, c + 1), 6); // 距離 √2 → 5.66 → 6
        assert_eq!(at(&df, c - 2, c - 1), 9); // 距離 √5 → 8.94 → 9
    }

    #[test]
    fn square_edges() {
        // 10x10 の中の 2x2 の四角（x,y = 4..6）
        let mut pts = Vec::new();
        for y in 4..6 {
            for x in 4..6 {
                pts.push((x, y));
            }
        }
        let df = distance_field(&image(10, 10, &pts), 10, 10);
        // 左の辺から1px・3px・4px（上の辺から4px）
        assert_eq!(at(&df, PAD + 3, PAD + 4), 4);
        assert_eq!(at(&df, PAD, PAD + 4), 16);
        assert_eq!(at(&df, PAD + 5, PAD), 16);
        // 辺の内側は 0
        assert_eq!(at(&df, PAD + 4, PAD + 4), 0);
        // 余白の外（絵の外）も距離が続く
        assert_eq!(at(&df, PAD + 4, PAD + 6), 4);
    }

    #[test]
    fn diagonal_is_euclidean() {
        // 左上の1画素から (3,4) は距離 5（3-4-5）
        let df = distance_field(&image(8, 8, &[(0, 0)]), 8, 8);
        assert_eq!(at(&df, PAD + 3, PAD + 4), 20); // 5 × 4
        assert_eq!(at(&df, PAD + 4, PAD + 3), 20);

        // 乱雑な形でも総当たりと一致する（厳密さの確認）
        let (w, h) = (12u32, 9u32);
        let mut seed = 12345u64;
        let mut pts = Vec::new();
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                if (seed >> 33) % 5 == 0 {
                    pts.push((x, y));
                }
            }
        }
        let px = image(w, h, &pts);
        let df = distance_field(&px, w, h);
        for gy in 0..df.height {
            for gx in 0..df.width {
                let mut best = f64::INFINITY;
                for &(x, y) in &pts {
                    let dx = gx as f64 - (x + PAD) as f64;
                    let dy = gy as f64 - (y + PAD) as f64;
                    best = best.min(dx * dx + dy * dy);
                }
                let want = if best.is_finite() { (best.sqrt().min(MAX_DIST) * 4.0).round() as u8 } else { 255 };
                assert_eq!(at(&df, gx, gy), want, "({gx},{gy})");
            }
        }
    }

    #[test]
    fn empty_image_is_all_far() {
        let df = distance_field(&image(6, 4, &[]), 6, 4);
        assert!(df.data.iter().all(|&v| v == 255));
        assert_eq!(df.data.len(), ((6 + 2 * PAD) * (4 + 2 * PAD)) as usize);
    }

    #[test]
    fn padding_size() {
        // 1x1 の形を余白の真ん中に置く。大きさは 97x97
        let df = distance_field(&image(1, 1, &[(0, 0)]), 1, 1);
        assert_eq!((df.width, df.height), (1 + 2 * PAD, 1 + 2 * PAD));
        assert_eq!(df.data.len(), (df.width * df.height) as usize);
        let c = PAD;
        assert_eq!(at(&df, c, c), 0);
        assert_eq!(at(&df, 0, c), 192); // 距離 48 → 192
        assert_eq!(at(&df, c - 1, c), 4); // 距離 1 → 4
        assert_eq!(at(&df, 0, 0), 255); // 角は 67.9 px 先で上限を超える
    }
}
