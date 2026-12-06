//! 喋っているかどうかから、表示する絵（黙っている時・喋っている時）と動きの強さを決める。
//!
//! 喋り終わりの知らせのあと、少し（既定0.2秒）待ってから黙りに戻す。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Silent,
    Talking,
}

pub struct Animator {
    /// Discordからの知らせそのもの
    talking: bool,
    /// 待ち時間を含めて「喋っている」とみなすか
    active: bool,
    release_left: f32,
    /// 動きの強さ 0〜1（喋り始めで上がり、終わると下がる）
    amp: f32,
    /// 経過時間（動きの計算用）
    pub time: f32,
    pub release_delay: f32,
}

impl Animator {
    pub fn new() -> Self {
        Self { talking: false, active: false, release_left: 0.0, amp: 0.0, time: 0.0, release_delay: 0.2 }
    }

    pub fn set_talking(&mut self, talking: bool) {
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
        let target = if self.active { 1.0 } else { 0.0 };
        let step = dt * 8.0;
        self.amp = if self.amp < target { (self.amp + step).min(target) } else { (self.amp - step).max(target) };
    }

    pub fn frame(&self) -> Frame {
        if self.active {
            Frame::Talking
        } else {
            Frame::Silent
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
        let mut a = Animator::new();
        a.tick(0.1);
        assert_eq!(a.frame(), Frame::Silent);
        a.set_talking(true);
        assert_eq!(a.frame(), Frame::Talking);
    }

    #[test]
    fn stays_talking_picture_while_talking() {
        let mut a = Animator::new();
        a.set_talking(true);
        for _ in 0..100 {
            a.tick(1.0 / 60.0);
            assert_eq!(a.frame(), Frame::Talking);
        }
    }

    #[test]
    fn release_delay_then_silent() {
        let mut a = Animator::new();
        a.set_talking(true);
        a.tick(0.05);
        a.set_talking(false);
        a.tick(0.1);
        assert_eq!(a.frame(), Frame::Talking, "待ち時間の間は喋りの絵のまま");
        a.tick(0.15);
        assert_eq!(a.frame(), Frame::Silent);
    }

    #[test]
    fn short_gap_does_not_reset() {
        let mut a = Animator::new();
        a.set_talking(true);
        a.tick(0.05);
        a.set_talking(false);
        a.tick(0.1);
        a.set_talking(true); // 0.2秒以内に再開
        a.tick(0.3);
        assert_eq!(a.frame(), Frame::Talking);
    }

    #[test]
    fn amp_ramps() {
        let mut a = Animator::new();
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
