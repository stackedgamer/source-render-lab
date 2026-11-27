// Time in whole flicks (1/705 600 000 s), which divide every common frame and
// sound rate, so cuts land exactly on frames and never drift.

use std::ops::{Add, Neg, Sub};

pub const FLICKS: i64 = 705_600_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Time(pub i64);

impl Time {
    pub const ZERO: Time = Time(0);

    pub fn from_secs(s: f64) -> Time {
        Time((s * FLICKS as f64).round() as i64)
    }

    pub fn secs(self) -> f64 {
        self.0 as f64 / FLICKS as f64
    }

    /// "1:05.25" (minutes, seconds), or "1:02:05.25" past an hour.
    pub fn label(self) -> String {
        let s = self.secs().max(0.0);
        let h = (s / 3600.0) as u64;
        let m = ((s - h as f64 * 3600.0) / 60.0) as u64;
        let rest = s - h as f64 * 3600.0 - m as f64 * 60.0;
        if h > 0 {
            format!("{h}:{m:02}:{rest:05.2}")
        } else {
            format!("{m}:{rest:05.2}")
        }
    }
}

impl Add for Time {
    type Output = Time;
    fn add(self, o: Time) -> Time {
        Time(self.0 + o.0)
    }
}

impl Sub for Time {
    type Output = Time;
    fn sub(self, o: Time) -> Time {
        Time(self.0 - o.0)
    }
}

impl Neg for Time {
    type Output = Time;
    fn neg(self) -> Time {
        Time(-self.0)
    }
}

/// A frame rate as a fraction (60/1, 30000/1001).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

impl Rate {
    pub const fn new(num: u32, den: u32) -> Rate {
        Rate { num, den }
    }

    /// "60/1", "30000/1001" or "60" (ffprobe's r_frame_rate).
    pub fn parse(s: &str) -> Option<Rate> {
        let (a, b) = s.trim().split_once('/').unwrap_or((s.trim(), "1"));
        let (num, den) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
        (num > 0 && den > 0).then_some(Rate { num, den })
    }

    pub fn fps(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// The frame that shows at `t` (frames start at 0).
    pub fn index(self, t: Time) -> i64 {
        (t.0 as i128 * self.num as i128).div_euclid(FLICKS as i128 * self.den as i128) as i64
    }

    /// When frame `n` starts.
    pub fn at(self, n: i64) -> Time {
        Time((n as i128 * FLICKS as i128 * self.den as i128).div_euclid(self.num as i128) as i64)
    }

    /// The nearest frame start.
    pub fn snap(self, t: Time) -> Time {
        let n = self.index(t);
        let (a, b) = (self.at(n), self.at(n + 1));
        if t - a <= b - t {
            a
        } else {
            b
        }
    }

    /// One frame's length.
    pub fn frame(self) -> Time {
        self.at(1)
    }

    pub fn label(self) -> String {
        if self.den == 1 {
            format!("{}", self.num)
        } else {
            format!("{}/{}", self.num, self.den)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_rates_divide_exactly() {
        for (num, den) in
            [(24, 1), (25, 1), (30, 1), (60, 1), (120, 1), (144, 1), (240, 1), (30000, 1001), (60000, 1001)]
        {
            let r = Rate::new(num, den);
            assert_eq!((FLICKS as i128 * den as i128) % num as i128, 0, "{num}/{den}");
            // An hour of frames, no drift.
            let n = (3600 * num / den) as i64;
            assert_eq!(r.index(r.at(n)), n);
        }
        for hz in [44_100, 48_000, 96_000] {
            assert_eq!(FLICKS % hz, 0);
        }
    }

    #[test]
    fn index_and_snap() {
        let r = Rate::new(60, 1);
        assert_eq!(r.frame(), Time(11_760_000));
        assert_eq!(r.index(Time(11_759_999)), 0);
        assert_eq!(r.index(Time(11_760_000)), 1);
        assert_eq!(r.snap(Time(5_000_000)), Time(0));
        assert_eq!(r.snap(Time(6_000_000)), Time(11_760_000));
        assert_eq!(r.index(Time(-1)), -1);
    }

    #[test]
    fn parse_and_label() {
        assert_eq!(Rate::parse("60/1"), Some(Rate::new(60, 1)));
        assert_eq!(Rate::parse("60"), Some(Rate::new(60, 1)));
        assert_eq!(Rate::parse("0/0"), None);
        assert_eq!(Time::from_secs(65.25).label(), "1:05.25");
        assert_eq!(Time::from_secs(3725.5).label(), "1:02:05.50");
    }
}
