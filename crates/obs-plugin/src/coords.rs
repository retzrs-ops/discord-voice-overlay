//! グループの中のアイテムの位置を、画面（キャンバス）の絶対座標と、グループからの相対座標で行き来する計算。
//!
//! OBS のグループの中のアイテムの位置は、グループの原点からの相対座標。
//! グループの原点は、中身が増減するたびに OBS が動かし直すので、こちらでは絶対座標で扱い、
//! OBS に書く時だけ相対に直す。回転は考えない。OBS には依存しない（試験できる）。

use crate::config::Transform;

/// 0 や不正な拡大率で割らないようにする
fn safe(s: f32) -> f32 {
    if s.is_finite() && s.abs() > 1e-6 { s } else { 1.0 }
}

/// 相対 → 絶対。`group` が None（トップ直下）ならそのまま
pub fn to_abs(group: Option<&Transform>, rel: &Transform) -> Transform {
    match group {
        None => *rel,
        Some(g) => Transform {
            x: g.x + rel.x * g.sx,
            y: g.y + rel.y * g.sy,
            sx: rel.sx * g.sx,
            sy: rel.sy * g.sy,
        },
    }
}

/// 絶対 → 相対。`group` が None（トップ直下）ならそのまま
pub fn to_rel(group: Option<&Transform>, abs: &Transform) -> Transform {
    match group {
        None => *abs,
        Some(g) => {
            let (gsx, gsy) = (safe(g.sx), safe(g.sy));
            Transform {
                x: (abs.x - g.x) / gsx,
                y: (abs.y - g.y) / gsy,
                sx: abs.sx / gsx,
                sy: abs.sy / gsy,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(x: f32, y: f32, sx: f32, sy: f32) -> Transform {
        Transform { x, y, sx, sy }
    }

    #[test]
    fn top_level_is_identity() {
        let a = t(10.0, 20.0, 0.5, 0.6);
        assert_eq!(to_abs(None, &a), a);
        assert_eq!(to_rel(None, &a), a);
    }

    #[test]
    fn group_with_offset_only() {
        let g = t(229.0, 719.0, 1.0, 1.0);
        let abs = to_abs(Some(&g), &t(5.0, -7.0, 0.6, 0.6));
        assert_eq!(abs, t(234.0, 712.0, 0.6, 0.6));
    }

    #[test]
    fn group_with_scale() {
        let g = t(100.0, 50.0, 2.0, 0.5);
        let abs = to_abs(Some(&g), &t(10.0, 40.0, 0.5, 1.0));
        assert_eq!(abs, t(120.0, 70.0, 1.0, 0.5));
    }

    #[test]
    fn round_trip() {
        let g = t(-30.0, 719.5, 1.25, 0.8);
        let abs = t(20.0, 800.0, 0.6, 0.6);
        let back = to_abs(Some(&g), &to_rel(Some(&g), &abs));
        assert!((back.x - abs.x).abs() < 1e-3);
        assert!((back.y - abs.y).abs() < 1e-3);
        assert!((back.sx - abs.sx).abs() < 1e-5);
        assert!((back.sy - abs.sy).abs() < 1e-5);
    }

    #[test]
    fn zero_group_scale_does_not_blow_up() {
        let g = t(10.0, 10.0, 0.0, 0.0);
        let r = to_rel(Some(&g), &t(30.0, 40.0, 1.0, 1.0));
        assert!(r.x.is_finite() && r.y.is_finite() && r.sx.is_finite());
    }
}
