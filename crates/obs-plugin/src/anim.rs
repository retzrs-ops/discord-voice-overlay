//! 喋っているかどうかから、表示する絵（黙り・口開き・口閉じ）と動きの強さを決める。
//!
//! 口パクは簡易版：喋っている間、口開きと口閉じを少しランダムな間隔で交互に出す（音量とは連動しない）。
//! 喋り終わりの知らせのあと、少し（既定0.2秒）待ってから黙りに戻す。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Silent,
    Open,
    Closed,
}

pub struct Animator {
    /// Discordからの知らせそのもの
    talking: bool,
    /// 待ち時間を含めて「喋っている」とみなすか
    active: bool,
    release_left: f32,
    mouth_open: bool,
    flap_left: f32,
    rng: u64,
    /// 動きの強さ 0〜1（喋り始めで上がり、終わると下がる）
    amp: f32,
    /// 経過時間（動きの計算用）
    pub time: f32,
    pub release_delay: f32,
    pub flap_speed: i64,
}

impl Animator {
    pub fn new(seed: u64) -> Self {
        Self {
            talking: false,
            active: false,
            release_left: 0.0,
            mouth_open: false,
            flap_left: 0.0,
            rng: seed | 1,
            amp: 0.0,
            time: 0.0,
            release_delay: 0.2,
            flap_speed: crate::config::DEFAULT_FLAP_SPEED,
        }
    }

    fn rand01(&mut self) -> f32 {
        // xorshift64
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    /// 速さ 1〜5 に応じた、口を切り替える間隔（秒）。±40% ゆらす
    fn next_interval(&mut self) -> f32 {
        let base = match self.flap_speed.clamp(1, 5) {
            1 => 0.22,
            2 => 0.17,
            3 => 0.13,
            4 => 0.10,
            _ => 0.08,
        };
        base * (0.6 + 0.8 * self.rand01())
    }

    pub fn set_talking(&mut self, talking: bool) {
        if talking && !self.active {
            // 喋り始めは口開きから
            self.mouth_open = true;
            self.flap_left = self.next_interval();
        }
        if talking {
            self.active = true;
        } else if self.talking {
            self.release_left = self.release_delay;
        }
        self.talking = talking;
    }

    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.5);
        self.time += dt;
        if self.active && !self.talking {
            self.release_left -= dt;
            if self.release_left <= 0.0 {
                self.active = false;
            }
        }
        if self.active {
            self.flap_left -= dt;
            while self.flap_left <= 0.0 {
                self.mouth_open = !self.mouth_open;
                self.flap_left += self.next_interval();
            }
        }
        let target = if self.active { 1.0 } else { 0.0 };
        let step = dt * 8.0;
        self.amp = if self.amp < target { (self.amp + step).min(target) } else { (self.amp - step).max(target) };
    }

    pub fn frame(&self) -> Frame {
        match (self.active, self.mouth_open) {
            (false, _) => Frame::Silent,
            (true, true) => Frame::Open,
            (true, false) => Frame::Closed,
        }
    }

    pub fn amp(&self) -> f32 {
        self.amp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_until_talking() {
        let mut a = Animator::new(1);
        a.tick(0.1);
        assert_eq!(a.frame(), Frame::Silent);
        a.set_talking(true);
        assert_eq!(a.frame(), Frame::Open);
    }

    #[test]
    fn flaps_while_talking() {
        let mut a = Animator::new(42);
        a.set_talking(true);
        let mut changes = 0;
        let mut last = a.frame();
        for _ in 0..100 {
            a.tick(1.0 / 60.0);
            let f = a.frame();
            assert_ne!(f, Frame::Silent);
            if f != last {
                changes += 1;
                last = f;
            }
        }
        // 約1.7秒で、間隔0.08〜0.18秒なら10回以上は切り替わる
        assert!(changes >= 8, "切り替わりが少ない: {changes}");
    }

    #[test]
    fn release_delay_then_silent() {
        let mut a = Animator::new(7);
        a.set_talking(true);
        a.tick(0.05);
        a.set_talking(false);
        a.tick(0.1);
        assert_ne!(a.frame(), Frame::Silent, "待ち時間の間は口パクを続ける");
        a.tick(0.15);
        assert_eq!(a.frame(), Frame::Silent);
    }

    #[test]
    fn short_gap_does_not_reset() {
        let mut a = Animator::new(9);
        a.set_talking(true);
        a.tick(0.05);
        a.set_talking(false);
        a.tick(0.1);
        a.set_talking(true); // 0.2秒以内に再開
        a.tick(0.3);
        assert_ne!(a.frame(), Frame::Silent);
    }

    #[test]
    fn amp_ramps() {
        let mut a = Animator::new(3);
        a.set_talking(true);
        a.tick(0.05);
        assert!(a.amp() > 0.0 && a.amp() < 1.0);
        a.tick(0.2);
        assert_eq!(a.amp(), 1.0);
        a.set_talking(false);
        for _ in 0..30 {
            a.tick(0.05);
        }
        assert_eq!(a.amp(), 0.0);
    }
}
