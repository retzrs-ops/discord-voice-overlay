//! 参加者の位置・大きさを「動かした時点で」保存するための判定（OBSに依存しない純粋な部分）。

use std::time::{Duration, Instant};

use crate::config::Transform;

/// 位置（px）がこれ以上ずれたら「動かした」とみなす
const POS_EPS: f32 = 0.5;
/// 拡大率がこれ以上ずれたら「大きさを変えた」とみなす
const SCALE_EPS: f32 = 0.001;

/// 保存してよい値か（拡大率が0・無限・数でない値は、読み込み途中などの不正な値なので覚えない）
pub fn is_valid(t: &Transform) -> bool {
    [t.x, t.y, t.sx, t.sy].iter().all(|v| v.is_finite()) && t.sx != 0.0 && t.sy != 0.0
}

/// 保存済みの値と、いまの値で、保存し直すべき違いがあるか
pub fn differs(saved: Option<&Transform>, now: &Transform) -> bool {
    match saved {
        None => true,
        Some(s) => {
            (s.x - now.x).abs() >= POS_EPS
                || (s.y - now.y).abs() >= POS_EPS
                || (s.sx - now.sx).abs() >= SCALE_EPS
                || (s.sy - now.sy).abs() >= SCALE_EPS
        }
    }
}

/// 動かしている間は待ち、止まって一定時間たったら1回だけ「保存してよい」と答える
#[derive(Default)]
pub struct Debounce {
    pub(crate) last_change: Option<Instant>,
}

impl Debounce {
    pub fn changed(&mut self, now: Instant) {
        self.last_change = Some(now);
    }

    pub fn take_due(&mut self, now: Instant, quiet: Duration) -> bool {
        match self.last_change {
            Some(t) if now.saturating_duration_since(t) >= quiet => {
                self.last_change = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(x: f32, y: f32, s: f32) -> Transform {
        Transform { x, y, sx: s, sy: s }
    }

    #[test]
    fn differs_detects_moves_and_scale() {
        assert!(differs(None, &t(0.0, 0.0, 1.0)));
        assert!(!differs(Some(&t(10.0, 20.0, 0.6)), &t(10.2, 19.8, 0.6)));
        assert!(differs(Some(&t(10.0, 20.0, 0.6)), &t(12.0, 20.0, 0.6)));
        assert!(differs(Some(&t(10.0, 20.0, 0.6)), &t(10.0, 20.0, 0.7)));
    }

    #[test]
    fn invalid_values_are_rejected() {
        assert!(is_valid(&t(1.0, 2.0, 0.5)));
        assert!(!is_valid(&t(1.0, 2.0, 0.0)));
        assert!(!is_valid(&t(f32::NAN, 2.0, 1.0)));
        assert!(!is_valid(&t(1.0, f32::INFINITY, 1.0)));
    }

    #[test]
    fn debounce_waits_until_quiet_then_fires_once() {
        let q = Duration::from_secs(1);
        let t0 = Instant::now();
        let mut d = Debounce::default();
        assert!(!d.take_due(t0, q)); // 変化なし
        d.changed(t0);
        assert!(!d.take_due(t0 + Duration::from_millis(500), q));
        d.changed(t0 + Duration::from_millis(900)); // 動かし続けている
        assert!(!d.take_due(t0 + Duration::from_millis(1500), q));
        assert!(d.take_due(t0 + Duration::from_millis(1900), q));
        assert!(!d.take_due(t0 + Duration::from_secs(5), q)); // 1回だけ
    }
}
