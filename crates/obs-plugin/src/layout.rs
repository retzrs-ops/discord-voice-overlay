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

/// アイコン（Discordのアイコン）の大・中・小の一辺（px）。ここを変えれば大きさを調整できる
pub const ICON_LARGE: f32 = 256.0;
pub const ICON_MEDIUM: f32 = 160.0;
pub const ICON_SMALL: f32 = 96.0;

/// 大きさの選択から一辺（px）。「そのまま」は None
pub fn icon_px(s: crate::config::IconSize) -> Option<f32> {
    use crate::config::IconSize::*;
    match s {
        Large => Some(ICON_LARGE),
        Medium => Some(ICON_MEDIUM),
        Small => Some(ICON_SMALL),
        Keep => None,
    }
}

/// 名前の文字の高さ（px）の目安。絵の幅に対する割合（%）。最低 8px
pub fn name_font_px(img_w: u32, percent: i64) -> u32 {
    ((img_w as f32 * percent as f32 / 100.0).round() as u32).max(8)
}

/// 名前の左上の位置（絵の左上を原点とした px）。`None`（表示しない）の時は None。
/// 絵の位置・大きさには影響せず、はみ出す分はそのまま描く。
/// - 下: 絵の下端から gap の下、上: 名前の下端が絵の上端から gap の上
/// - 左右は align（左そろえ・中央・右そろえ）で、絵の幅の中に置く
/// - 自由: (dx, dy) をそのまま使う
pub fn name_origin(
    mode: crate::config::NameMode,
    align: crate::config::NameAlign,
    img_w: f32,
    img_h: f32,
    name_w: f32,
    name_h: f32,
    gap: f32,
    dx: f32,
    dy: f32,
) -> Option<(f32, f32)> {
    use crate::config::{NameAlign, NameMode};
    let x_aligned = match align {
        NameAlign::Left => 0.0,
        NameAlign::Center => (img_w - name_w) / 2.0,
        NameAlign::Right => img_w - name_w,
    };
    match mode {
        NameMode::None => None,
        NameMode::Below => Some((x_aligned, img_h + gap)),
        NameMode::Above => Some((x_aligned, -(name_h + gap))),
        NameMode::Free => Some((dx, dy)),
    }
}

/// 名前（文字の幅 text_w）が収まる最大の幅。絵の幅を目安にし、「自由」の時は絵の幅の2倍まで許す
pub fn name_max_width(img_w: u32, mode: crate::config::NameMode) -> u32 {
    let w = if mode == crate::config::NameMode::Free { img_w * 2 } else { img_w };
    w.max(16)
}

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

/// 画面（0,0 〜 cw,ch）に見えている部分の割合（0.0 〜 1.0）
pub fn visible_ratio(r: &Rect, cw: f32, ch: f32) -> f32 {
    let area = r.w * r.h;
    if area <= 0.0 {
        return 1.0;
    }
    let vw = (r.right().min(cw) - r.x.max(0.0)).max(0.0);
    let vh = (r.bottom().min(ch) - r.y.max(0.0)).max(0.0);
    vw * vh / area
}

/// 「画面内に呼ぶ」ボタン用。完全に外へ出ている、または半分以上はみ出している人を、
/// 大きさはそのままで画面内に入る位置へ動かす（いちばん近い画面内へ）。
/// 大きさが画面より大きい時だけ、収まる倍率に縮める。動かす必要がなければ None
pub fn bring_inside(r: &Rect, cw: f32, ch: f32) -> Option<Placement> {
    if r.w <= 0.0 || r.h <= 0.0 || visible_ratio(r, cw, ch) > 0.5 {
        return None;
    }
    let k = (cw / r.w).min(ch / r.h).min(1.0);
    let (sw, sh) = (r.w * k, r.h * k);
    let x = r.x.clamp(0.0, (cw - sw).max(0.0));
    let y = r.y.clamp(0.0, (ch - sh).max(0.0));
    Some(Placement { x, y, k })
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

/// 新しく入った人（表示の大きさ `w` × `h`）の置き場所。
/// 画面内にいる人（`others`）のうち最も右にいる人の右端 + GAP を x にし、下端は画面の下から20px上にそろえる。
/// 誰もいなければ左端（LEFT_MARGIN）。右に収まらなければ `plan`（縮める・空いた隙間を探す）に任せる。
/// すでにいる人は動かさない（この関数は新しい人の位置だけを決める）。
pub fn plan_next(cw: f32, ch: f32, w: f32, h: f32, others: &[Rect]) -> Placement {
    let inside: Vec<Rect> = others.iter().copied().filter(|o| fits(o, cw, ch)).collect();
    let x = inside.iter().map(|o| o.right() + GAP).fold(LEFT_MARGIN, f32::max);
    let max_h = (ch - BOTTOM_MARGIN - TOP_MARGIN).max(1.0);
    if h <= max_h && x + w <= cw {
        return Placement { x, y: ch - BOTTOM_MARGIN - h, k: 1.0 };
    }
    plan(cw, ch, w, h, &inside)
}

/// 大きさを一辺 `side` の正方形に変える。左端と下端は保つ（足元がずれない）
pub fn resize_keep_bottom_left(r: &Rect, side: f32) -> Rect {
    Rect { x: r.x, y: r.bottom() - side, w: side, h: side }
}

/// ソースの元の大きさが変わった時（アイコン⇔キャラ絵の切り替えなど）の、新しい位置・拡大率。
/// 見た目の高さ（元の高さ × 拡大率）と、左端・下端を保つ。幅は新しい絵の縦横比に従う（sx = sy）。
/// 旧・新どちらかの大きさが 0、同じ大きさ、拡大率が不正の時は None（何もしない）。`t` は絶対座標
pub fn rescale_on_source_change(old: (u32, u32), new: (u32, u32), t: &crate::config::Transform) -> Option<crate::config::Transform> {
    if old.0 == 0 || old.1 == 0 || new.0 == 0 || new.1 == 0 || old == new {
        return None;
    }
    if !(t.sy.is_finite() && t.sy.abs() > 1e-6 && t.x.is_finite() && t.y.is_finite()) {
        return None;
    }
    let shown_h = old.1 as f32 * t.sy.abs();
    let bottom = t.y + shown_h;
    let sy = shown_h / new.1 as f32;
    Some(crate::config::Transform { x: t.x, y: bottom - shown_h, sx: sy, sy })
}

/// 種類（アイコン⇔キャラ絵）を切り替えた時の、切り替え先の位置・拡大率（絶対座標）。
/// 切り替え先に保存済み（`saved`）があればそのまま使い、無ければ見た目の高さ・左下を保つ計算で作る
pub fn switch_kind_transform(
    saved: Option<&crate::config::Transform>,
    old: (u32, u32),
    new: (u32, u32),
    cur: &crate::config::Transform,
) -> Option<crate::config::Transform> {
    if let Some(s) = saved {
        if crate::persist::is_valid(s) {
            return Some(*s);
        }
    }
    rescale_on_source_change(old, new, cur)
}

/// 一辺 `px` の正方形にそろえる（アイコンの大・中・小）。下端と左端は `t` の見た目のまま。`size` は絵の元の大きさ
pub fn with_icon_px(t: &crate::config::Transform, size: (u32, u32), px: f32) -> crate::config::Transform {
    let bottom = t.y + size.1 as f32 * t.sy.abs();
    crate::config::Transform { x: t.x, y: bottom - px, sx: px / size.0 as f32, sy: px / size.1 as f32 }
}

/// 全員（入った順の表示の大きさ）を、左から右へ下端をそろえて1列に並べ直す。結果は入力と同じ順。
/// 1列に収まらない（横幅・高さ）時は、全員を同じ倍率でまとめて縮める（`Placement::k` は全員同じ値）
pub fn plan_row(cw: f32, ch: f32, sizes: &[(f32, f32)]) -> Vec<Placement> {
    if sizes.is_empty() {
        return Vec::new();
    }
    let total_w: f32 = sizes.iter().map(|s| s.0).sum();
    let max_h = sizes.iter().map(|s| s.1).fold(1.0_f32, f32::max);
    let avail_w = (cw - LEFT_MARGIN * 2.0 - GAP * (sizes.len() - 1) as f32).max(1.0);
    let avail_h = (ch - BOTTOM_MARGIN - TOP_MARGIN).max(1.0);
    let k = (avail_w / total_w.max(1.0)).min(avail_h / max_h).min(1.0);
    let mut x = LEFT_MARGIN;
    sizes
        .iter()
        .map(|&(w, h)| {
            let p = Placement { x, y: ch - BOTTOM_MARGIN - h * k, k };
            x += w * k + GAP;
            p
        })
        .collect()
}

/// 全員（入った順の表示の大きさ）を、左端 x=20 にそろえて上から下へ1列に並べ直す。結果は入力と同じ順。
/// 上端は `TOP_MARGIN`、人と人の間は `GAP`。収まらない時は、全員を同じ倍率でまとめて縮める
pub fn plan_column(cw: f32, ch: f32, sizes: &[(f32, f32)]) -> Vec<Placement> {
    if sizes.is_empty() {
        return Vec::new();
    }
    let total_h: f32 = sizes.iter().map(|s| s.1).sum();
    let max_w = sizes.iter().map(|s| s.0).fold(1.0_f32, f32::max);
    let avail_h = (ch - TOP_MARGIN - BOTTOM_MARGIN - GAP * (sizes.len() - 1) as f32).max(1.0);
    let avail_w = (cw - LEFT_MARGIN * 2.0).max(1.0);
    let k = (avail_h / total_h.max(1.0)).min(avail_w / max_w).min(1.0);
    let mut y = TOP_MARGIN;
    sizes
        .iter()
        .map(|&(_, h)| {
            let p = Placement { x: LEFT_MARGIN, y, k };
            y += h * k + GAP;
            p
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescale_keeps_visual_height_and_bottom() {
        use crate::config::Transform;
        // アイコン（256px）を 0.6 倍で表示（高さ153.6、下端 400+153.6）→ 1000x2000 のキャラ絵
        let t = Transform { x: 50.0, y: 400.0, sx: 0.6, sy: 0.6 };
        let n = rescale_on_source_change((256, 256), (1000, 2000), &t).unwrap();
        assert!((n.sy - 0.0768).abs() < 1e-5 && (n.sx - n.sy).abs() < 1e-9);
        assert!((n.y + 2000.0 * n.sy - 553.6).abs() < 1e-3); // 下端は同じ
        assert_eq!(n.x, 50.0);
        // 逆向き（キャラ絵 → アイコン）
        let b = rescale_on_source_change((1000, 2000), (256, 256), &n).unwrap();
        assert!((b.sy - 0.6).abs() < 1e-4);
        assert!((b.y + 256.0 * b.sy - 553.6).abs() < 1e-2);
    }

    #[test]
    fn switch_uses_saved_slot_else_computes() {
        use crate::config::Transform;
        let cur = Transform { x: 50.0, y: 400.0, sx: 0.6, sy: 0.6 };
        let saved = Transform { x: 700.0, y: 100.0, sx: 0.3, sy: 0.3 };
        assert_eq!(switch_kind_transform(Some(&saved), (256, 256), (1000, 2000), &cur), Some(saved));
        let n = switch_kind_transform(None, (256, 256), (1000, 2000), &cur).unwrap();
        assert!((n.sy - 0.0768).abs() < 1e-5);
        // 保存値が不正なら計算に回る
        let bad = Transform { sx: 0.0, ..saved };
        assert_eq!(switch_kind_transform(Some(&bad), (256, 256), (1000, 2000), &cur), Some(n));
    }

    #[test]
    fn icon_px_keeps_left_bottom() {
        use crate::config::Transform;
        let t = Transform { x: 10.0, y: 100.0, sx: 0.5, sy: 0.5 }; // 2000高 → 見た目1000、下端1100
        let n = with_icon_px(&t, (1000, 2000), 160.0);
        assert!((n.y + 160.0 - 1100.0).abs() < 1e-3 && (n.sx * 1000.0 - 160.0).abs() < 1e-3 && n.x == 10.0);
    }

    #[test]
    fn rescale_ignores_unknown_or_same() {
        use crate::config::Transform;
        let t = Transform { x: 0.0, y: 0.0, sx: 1.0, sy: 1.0 };
        assert!(rescale_on_source_change((0, 0), (100, 100), &t).is_none());
        assert!(rescale_on_source_change((100, 100), (0, 0), &t).is_none());
        assert!(rescale_on_source_change((100, 100), (100, 100), &t).is_none());
        let bad = Transform { sy: 0.0, ..t };
        assert!(rescale_on_source_change((100, 100), (50, 50), &bad).is_none());
    }

    const CW: f32 = 1920.0;
    const CH: f32 = 1080.0;

    #[test]
    fn name_origin_positions() {
        use crate::config::{NameAlign::*, NameMode::*};
        let o = |m, a| name_origin(m, a, 200.0, 300.0, 100.0, 20.0, 4.0, -7.0, 9.0);
        assert_eq!(o(None, Center), Option::None);
        assert_eq!(o(Below, Center), Some((50.0, 304.0)));
        assert_eq!(o(Below, Left), Some((0.0, 304.0)));
        assert_eq!(o(Below, Right), Some((100.0, 304.0)));
        assert_eq!(o(Above, Center), Some((50.0, -24.0)));
        // 自由は左右そろえに関係なくずれのまま（負も可）
        assert_eq!(o(Free, Right), Some((-7.0, 9.0)));
    }

    #[test]
    fn name_font_and_width() {
        use crate::config::NameMode;
        assert_eq!(name_font_px(160, 15), 24);
        assert!(name_font_px(160, 22) > name_font_px(160, 10));
        assert_eq!(name_font_px(10, 10), 8);
        assert_eq!(name_max_width(160, NameMode::Below), 160);
        assert_eq!(name_max_width(160, NameMode::Free), 320);
        assert_eq!(name_max_width(4, NameMode::Below), 16);
    }

    #[test]
    fn bring_inside_moves_only_mostly_outside() {
        // 画面内・少しはみ出す（半分未満）は動かさない
        assert_eq!(bring_inside(&Rect { x: 10.0, y: 10.0, w: 100.0, h: 100.0 }, CW, CH), None);
        assert_eq!(bring_inside(&Rect { x: 1500.0, y: 400.0, w: 687.0, h: 609.0 }, CW, CH), None);
        // 完全に外：大きさそのまま、いちばん近い画面内へ
        let p = bring_inside(&Rect { x: 2500.0, y: 400.0, w: 100.0, h: 100.0 }, CW, CH).unwrap();
        assert_eq!((p.x, p.y, p.k), (1820.0, 400.0, 1.0));
        let p = bring_inside(&Rect { x: 10.0, y: -200.0, w: 100.0, h: 100.0 }, CW, CH).unwrap();
        assert_eq!((p.x, p.y, p.k), (10.0, 0.0, 1.0));
        // 半分以上はみ出す
        let p = bring_inside(&Rect { x: 1800.0, y: 100.0, w: 400.0, h: 200.0 }, CW, CH).unwrap();
        assert_eq!((p.x, p.y, p.k), (1520.0, 100.0, 1.0));
        // 画面より大きい絵だけ縮める
        let p = bring_inside(&Rect { x: -5000.0, y: 0.0, w: 3840.0, h: 1080.0 }, CW, CH).unwrap();
        assert_eq!((p.x, p.y, p.k), (0.0, 0.0, 0.5));
    }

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

    #[test]
    fn next_goes_right_of_rightmost() {
        let o = [
            Rect { x: 20.0, y: 800.0, w: 300.0, h: 260.0 },
            Rect { x: 700.0, y: 900.0, w: 100.0, h: 160.0 },
            Rect { x: 340.0, y: 800.0, w: 200.0, h: 260.0 },
        ];
        let p = plan_next(CW, CH, 200.0, 300.0, &o);
        assert_eq!(p.x, 700.0 + 100.0 + GAP);
        assert_eq!(p.y, CH - BOTTOM_MARGIN - 300.0);
        assert_eq!(p.k, 1.0);
    }

    #[test]
    fn next_starts_at_left_when_alone() {
        let p = plan_next(CW, CH, 200.0, 300.0, &[]);
        assert_eq!((p.x, p.k), (LEFT_MARGIN, 1.0));
    }

    #[test]
    fn next_does_not_move_others_and_stays_inside() {
        // 右に収まらない時は縮めるか隙間に置き、画面内に入る
        let o = [Rect { x: 20.0, y: 700.0, w: 1700.0, h: 360.0 }];
        let p = plan_next(CW, CH, 500.0, 400.0, &o);
        let r = Rect { x: p.x, y: p.y, w: 500.0 * p.k, h: 400.0 * p.k };
        assert!(fits(&r, CW, CH));
        assert!(p.k < 1.0);
    }

    #[test]
    fn resize_keeps_bottom_left() {
        let r = Rect { x: 100.0, y: 700.0, w: 154.0, h: 154.0 };
        let n = resize_keep_bottom_left(&r, ICON_LARGE);
        assert_eq!((n.x, n.y + n.h, n.w, n.h), (100.0, 854.0, 256.0, 256.0));
    }

    #[test]
    fn icon_px_values() {
        use crate::config::IconSize;
        assert_eq!(icon_px(IconSize::Large), Some(256.0));
        assert_eq!(icon_px(IconSize::Medium), Some(160.0));
        assert_eq!(icon_px(IconSize::Small), Some(96.0));
        assert_eq!(icon_px(IconSize::Keep), None);
    }

    #[test]
    fn row_is_left_to_right_with_common_bottom() {
        let v = plan_row(CW, CH, &[(200.0, 300.0), (100.0, 100.0), (160.0, 160.0)]);
        assert_eq!(v[0].x, LEFT_MARGIN);
        assert_eq!(v[1].x, LEFT_MARGIN + 200.0 + GAP);
        assert_eq!(v[2].x, LEFT_MARGIN + 200.0 + GAP + 100.0 + GAP);
        for (p, h) in v.iter().zip([300.0, 100.0, 160.0]) {
            assert_eq!(p.k, 1.0);
            assert_eq!(p.y + h, CH - BOTTOM_MARGIN);
        }
    }

    #[test]
    fn row_shrinks_when_too_wide_and_stays_inside() {
        let sizes = vec![(256.0, 256.0); 9];
        let v = plan_row(CW, CH, &sizes);
        let mut prev_right = 0.0;
        for (p, &(w, h)) in v.iter().zip(&sizes) {
            let r = Rect { x: p.x, y: p.y, w: w * p.k, h: h * p.k };
            assert!(fits(&r, CW, CH));
            assert!(r.x >= prev_right);
            prev_right = r.right();
        }
        assert!(v.last().unwrap().k < 1.0);
    }

    #[test]
    fn next_ignores_others_outside_screen() {
        let o = [Rect { x: 5000.0, y: 0.0, w: 100.0, h: 100.0 }];
        assert_eq!(plan_next(CW, CH, 200.0, 300.0, &o).x, LEFT_MARGIN);
    }

    #[test]
    fn column_is_top_to_bottom_with_common_left() {
        let v = plan_column(CW, CH, &[(200.0, 300.0), (100.0, 100.0), (160.0, 160.0)]);
        assert_eq!(v[0].y, TOP_MARGIN);
        assert_eq!(v[1].y, TOP_MARGIN + 300.0 + GAP);
        assert_eq!(v[2].y, TOP_MARGIN + 300.0 + GAP + 100.0 + GAP);
        for p in &v {
            assert_eq!(p.x, LEFT_MARGIN);
            assert_eq!(p.k, 1.0);
        }
    }

    #[test]
    fn column_shrinks_equally_when_too_tall_and_stays_inside() {
        let sizes = vec![(256.0, 256.0); 6];
        let v = plan_column(CW, CH, &sizes);
        let k = v[0].k;
        assert!(k < 1.0);
        let mut prev_bottom = 0.0;
        for (p, &(w, h)) in v.iter().zip(&sizes) {
            assert_eq!(p.k, k);
            let r = Rect { x: p.x, y: p.y, w: w * p.k, h: h * p.k };
            assert!(fits(&r, CW, CH));
            assert!(r.y >= prev_bottom);
            prev_bottom = r.bottom() + GAP - 0.01;
        }
    }

    #[test]
    fn column_empty_is_empty() {
        assert!(plan_column(CW, CH, &[]).is_empty());
    }
}
