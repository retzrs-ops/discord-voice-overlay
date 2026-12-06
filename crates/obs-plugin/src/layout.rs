//! 参加者の絵を、画面（キャンバス）の中に収めて左下から順に並べる計算。
//! OBSに依存しない純粋な関数だけを置く（試験できるように）。

/// 画面の下端からあける余白（px）
pub const BOTTOM_MARGIN: f32 = 20.0;
/// 左端の余白（px）
pub const LEFT_MARGIN: f32 = 20.0;
/// 絵と絵の間の余白（px）
pub const GAP: f32 = 10.0;
/// 画面の上端からあける余白（px）。これより大きい絵だけ、収まる大きさまで縮める
pub const TOP_MARGIN: f32 = 20.0;

/// 画面に表示される範囲（左上の位置と幅・高さ）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn right(&self) -> f32 {
        self.x + self.w
    }
    fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// 表示範囲が、画面（0,0 〜 cw,ch）の中に完全に入っているか
pub fn fits(r: &Rect, cw: f32, ch: f32) -> bool {
    r.x >= 0.0 && r.y >= 0.0 && r.right() <= cw && r.bottom() <= ch
}

/// 直した結果
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    /// いまの拡大率にかける倍率（1.0 以下）
    pub k: f32,
}

/// 左下から右へ、`others`（すでに枠内にいる人）と重ならない最初の x を探す。右にはみ出すなら None
fn find_x(w: f32, y: f32, h: f32, cw: f32, others: &[Rect]) -> Option<f32> {
    let mut x = LEFT_MARGIN;
    loop {
        let hit = others
            .iter()
            .filter(|o| o.x < x + w && o.right() > x && o.y < y + h && o.bottom() > y)
            .map(|o| o.right() + GAP)
            .fold(None, |a: Option<f32>, v| Some(a.map_or(v, |a| a.max(v))));
        match hit {
            Some(nx) => x = nx,
            None => break,
        }
    }
    (x + w <= cw).then_some(x)
}

/// 画面からはみ出した絵（表示の大きさ `w` × `h`）の直し方を決める。
/// 画面に入りきる絵は縮めない（拡大率はそのまま）。入りきらない絵だけ、画面に収まるぎりぎりの大きさまで縮める。
/// 下端を画面の下から20px上に揃え、左から順に空いている所へ置く。他の人と重なって置けなければ、さらに少しずつ縮める。
pub fn plan(cw: f32, ch: f32, w: f32, h: f32, others: &[Rect]) -> Placement {
    let max_h = (ch - BOTTOM_MARGIN - TOP_MARGIN).max(1.0);
    let max_w = (cw - LEFT_MARGIN * 2.0).max(1.0);
    let mut k = (max_h / h).min(max_w / w).min(1.0);
    for _ in 0..40 {
        let (sw, sh) = (w * k, h * k);
        let y = (ch - BOTTOM_MARGIN - sh).max(0.0);
        if let Some(x) = find_x(sw, y, sh, cw, others) {
            return Placement { x, y, k };
        }
        k *= 0.9;
    }
    // どうしても入らない時は、左端に重ねてでも画面内に置く
    let (sw, sh) = (w * k, h * k);
    Placement { x: LEFT_MARGIN.min((cw - sw).max(0.0)), y: (ch - BOTTOM_MARGIN - sh).max(0.0), k }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CW: f32 = 1920.0;
    const CH: f32 = 1080.0;

    #[test]
    fn fits_judges_inside() {
        assert!(fits(&Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 }, CW, CH));
        assert!(!fits(&Rect { x: 0.0, y: 1000.0, w: 100.0, h: 100.0 }, CW, CH));
        assert!(!fits(&Rect { x: -1.0, y: 0.0, w: 10.0, h: 10.0 }, CW, CH));
        assert!(!fits(&Rect { x: 1900.0, y: 0.0, w: 100.0, h: 10.0 }, CW, CH));
    }

    #[test]
    fn tall_image_is_shrunk_only_as_needed() {
        // 高さ 2000 の絵 → 画面に収まるぎりぎり（上下の余白を引いた高さ）まで縮む
        let p = plan(CW, CH, 1000.0, 2000.0, &[]);
        let r = Rect { x: p.x, y: p.y, w: 1000.0 * p.k, h: 2000.0 * p.k };
        assert!((r.h - (CH - BOTTOM_MARGIN - TOP_MARGIN)).abs() < 0.01);
        assert!(fits(&r, CW, CH));
        assert!((r.bottom() - (CH - BOTTOM_MARGIN)).abs() < 0.01);
        assert_eq!(p.x, LEFT_MARGIN);
    }

    #[test]
    fn image_that_fits_keeps_its_size() {
        // 高さ 900 の絵は画面（1080）に入るので、縮めない
        let p = plan(CW, CH, 600.0, 900.0, &[]);
        assert_eq!(p.k, 1.0);
        assert_eq!(p.y, CH - BOTTOM_MARGIN - 900.0);
    }

    #[test]
    fn small_image_is_not_enlarged() {
        let p = plan(CW, CH, 100.0, 100.0, &[]);
        assert_eq!(p.k, 1.0);
        assert_eq!(p.y, CH - BOTTOM_MARGIN - 100.0);
    }

    #[test]
    fn placed_to_the_right_of_others() {
        let o = [Rect { x: 20.0, y: 800.0, w: 300.0, h: 260.0 }];
        let p = plan(CW, CH, 200.0, 200.0, &o);
        assert_eq!(p.x, 20.0 + 300.0 + GAP);
    }

    #[test]
    fn others_in_other_rows_do_not_block() {
        let o = [Rect { x: 20.0, y: 0.0, w: 300.0, h: 100.0 }];
        assert_eq!(plan(CW, CH, 200.0, 200.0, &o).x, LEFT_MARGIN);
    }

    #[test]
    fn shrinks_more_when_no_room() {
        let o = [Rect { x: 20.0, y: 700.0, w: 1700.0, h: 360.0 }];
        let p = plan(CW, CH, 500.0, 400.0, &o);
        let r = Rect { x: p.x, y: p.y, w: 500.0 * p.k, h: 400.0 * p.k };
        assert!(fits(&r, CW, CH));
        assert!(p.k < 0.4);
        assert!(r.x >= o[0].right() + GAP - 0.01);
    }

    #[test]
    fn always_inside_even_if_crowded() {
        let o = [Rect { x: 0.0, y: 0.0, w: CW, h: CH }];
        let p = plan(CW, CH, 500.0, 400.0, &o);
        let r = Rect { x: p.x, y: p.y, w: 500.0 * p.k, h: 400.0 * p.k };
        assert!(fits(&r, CW, CH));
    }
}
