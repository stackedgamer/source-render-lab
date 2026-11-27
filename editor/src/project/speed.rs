// A clip's speed: which moment of its file shows at each moment of the
// timeline. A fixed percent is exact whole-flick arithmetic; keys (on the
// file's time, as placement's) ramp it in straight lines, and the time between
// two moments of the file is then the integral of 1/speed (a logarithm).

use super::{Clip, Keyed};
use crate::time::Time;

/// The speeds a clip can have, in percent.
pub const SPEED_RANGE: (f64, f64) = (10.0, 1000.0);

/// A speed as the project keeps it: in range, to a hundredth of a percent.
pub fn speed_value(percent: f64) -> f64 {
    let (lo, hi) = SPEED_RANGE;
    (percent.clamp(lo, hi) * 100.0).round() / 100.0
}

/// A fixed speed as a fraction (numerator over 10 000), for exact arithmetic.
fn ratio(percent: f64) -> i128 {
    (percent * 100.0).round() as i128
}

/// The file's own clock under keyed speed: how long the timeline takes from the
/// first key's file time to file time `s` (flicks, negative before it).
fn clock(keys: &[(Time, f64)], s: f64) -> f64 {
    let f = |k: usize| keys[k].1 / 100.0;
    let (s0, _) = keys[0];
    if s <= s0.0 as f64 {
        return (s - s0.0 as f64) / f(0);
    }
    let mut total = 0.0;
    for k in 0..keys.len() - 1 {
        let (a, b) = (keys[k].0 .0 as f64, keys[k + 1].0 .0 as f64);
        if s <= b {
            return total + piece(f(k), (f(k + 1) - f(k)) / (b - a), s - a);
        }
        total += piece(f(k), (f(k + 1) - f(k)) / (b - a), b - a);
    }
    let last = keys.len() - 1;
    total + (s - keys[last].0 .0 as f64) / f(last)
}

/// The timeline time across `ds` of file starting at speed `v`, the speed
/// changing by `slope` per flick of file.
fn piece(v: f64, slope: f64, ds: f64) -> f64 {
    if slope == 0.0 {
        ds / v
    } else {
        (slope * ds / v).ln_1p() / slope
    }
}

/// The inverse of `clock`: the file time at which the timeline has taken `t`.
fn unclock(keys: &[(Time, f64)], t: f64) -> f64 {
    let f = |k: usize| keys[k].1 / 100.0;
    let s0 = keys[0].0 .0 as f64;
    if t <= 0.0 {
        return s0 + t * f(0);
    }
    let mut total = 0.0;
    for k in 0..keys.len() - 1 {
        let (a, b) = (keys[k].0 .0 as f64, keys[k + 1].0 .0 as f64);
        let slope = (f(k + 1) - f(k)) / (b - a);
        let span = piece(f(k), slope, b - a);
        if t <= total + span {
            let dt = t - total;
            let ds = if slope == 0.0 { dt * f(k) } else { f(k) * (slope * dt).exp_m1() / slope };
            return a + ds;
        }
        total += span;
    }
    let last = keys.len() - 1;
    keys[last].0 .0 as f64 + (t - total) * f(last)
}

impl Clip {
    /// Plays its file at 100 %, with no keys: file and timeline move together.
    pub fn plain(&self) -> bool {
        self.speed.keys.is_empty() && self.speed.value == 100.0
    }

    /// The file time shown at timeline time `t` (also outside the clip: its
    /// crossfades show its file past its ends, at the speed held there).
    pub fn source(&self, t: Time) -> Time {
        let d = t - self.at;
        if self.speed.keys.is_empty() {
            let r = ratio(self.speed.value);
            return self.from + Time((d.0 as i128 * r).div_euclid(10_000) as i64);
        }
        let k = &self.speed.keys;
        Time(unclock(k, clock(k, self.from.0 as f64) + d.0 as f64).round() as i64)
    }

    /// When file time `s` shows: the first timeline instant showing it or later.
    pub fn timeline(&self, s: Time) -> Time {
        let mut t = if self.speed.keys.is_empty() {
            let r = ratio(self.speed.value);
            // The ceiling of (s - from) / speed.
            self.at + Time((-((-(s - self.from).0 as i128 * 10_000).div_euclid(r))) as i64)
        } else {
            let k = &self.speed.keys;
            self.at + Time((clock(k, s.0 as f64) - clock(k, self.from.0 as f64)).round() as i64)
        };
        // The float sum can be a few flicks off: settle on the exact instant.
        while self.source(t) < s {
            t = t + Time(1);
        }
        while self.source(t - Time(1)) >= s {
            t = t - Time(1);
        }
        t
    }

    /// The file time at its end (the first one it doesn't show).
    pub fn source_end(&self) -> Time {
        self.source(self.end())
    }

    /// The last timeline instant showing file time `s` or earlier.
    pub fn last_within(&self, s: Time) -> Time {
        self.timeline(s + Time(1)) - Time(1)
    }

    /// How much timeline its file has before its start (to its file's start).
    pub fn room_before(&self) -> Time {
        self.at - self.timeline(Time::ZERO)
    }

    /// How much timeline its file has after its end, the file `duration` long.
    pub fn room_after(&self, duration: Time) -> Time {
        self.last_within(duration) - self.end()
    }
}

impl Keyed {
    /// Every value and key multiplied by `f`.
    pub fn scaled(&self, f: f64) -> Keyed {
        Keyed { value: self.value * f, keys: self.keys.iter().map(|&(t, v)| (t, v * f)).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{ClipId, MediaId};
    use crate::time::Rate;

    fn clip(from: f64, at: f64, speed: Keyed) -> Clip {
        let s = Time::from_secs;
        Clip { speed, ..Clip::new(ClipId(1), MediaId(1), s(from), s(10.0), s(at)) }
    }

    #[test]
    fn fixed_speeds_are_frame_exact() {
        let r = Rate::new(60, 1);
        for (pct, num, den) in [(50.0, 1, 2), (150.0, 3, 2), (200.0, 2, 1), (25.0, 1, 4), (1000.0, 10, 1)] {
            let c = clip(2.0, 5.0, Keyed::fixed(pct));
            for n in 0..600 {
                // Timeline frame n of the clip shows file frame 120 + n * speed (rounded down).
                let shown = r.index(c.source(c.at + r.at(n)));
                assert_eq!(shown, 120 + n * num / den, "{pct} % frame {n}");
                // And that file frame first shows at the first timeline instant it should.
                let s = r.at(120 + n * num / den);
                let t = c.timeline(s);
                assert!(c.source(t) >= s && c.source(t - Time(1)) < s, "{pct} % frame {n}");
            }
        }
        // A third: frames 0, 0, 0, 1, 1, 1, ... (each repeats three times), no drift over a minute.
        let c = clip(0.0, 0.0, Keyed::fixed(33.33));
        let shown: Vec<i64> = (0..9).map(|n| r.index(c.source(r.at(n)))).collect();
        assert_eq!(shown, [0, 0, 0, 0, 1, 1, 1, 2, 2], "33.33 % is a hair under a third");
        let c = clip(0.0, 0.0, Keyed::fixed(150.0));
        assert_eq!(c.source(Time::from_secs(60.0)), Time::from_secs(90.0));
        assert_eq!(c.timeline(Time::from_secs(90.0)), Time::from_secs(60.0));
        assert!(clip(0.0, 0.0, Keyed::fixed(100.0)).plain());
    }

    /// The reference: the timeline time to reach file time `s` from `from`, summed in tiny steps.
    fn integrate(k: &Keyed, from: f64, s: f64) -> f64 {
        let n = 200_000;
        let h = (s - from) / n as f64;
        (0..n).map(|i| h / (k.at(Time::from_secs(from + (i as f64 + 0.5) * h)) / 100.0)).sum()
    }

    #[test]
    fn ramps_follow_the_keys() {
        let s = Time::from_secs;
        // 100 % until 1 s of the file, down to 25 % at 3 s, back to 100 % at 4 s, held after.
        let mut k = Keyed::fixed(100.0);
        for (t, v) in [(1.0, 100.0), (3.0, 25.0), (4.0, 100.0)] {
            k.set_key(s(t), v);
        }
        let c = clip(0.5, 2.0, k.clone());
        // Before the ramp: plain.
        assert_eq!(c.source(s(2.25)), s(0.75));
        // File time 1 → 3 at 100 % → 25 % in a straight line on the file's time:
        // ∫ ds / v = 2 s × ln(4) / 0.75 = 3.697 s of timeline.
        let expect = 2.0 * 4f64.ln() / 0.75;
        assert!((integrate(&k, 1.0, 3.0) - expect).abs() < 1e-6);
        let t3 = c.timeline(s(3.0));
        assert!((t3.secs() - (2.5 + expect)).abs() < 1e-6, "{}", t3.secs());
        // Against the summed reference across the whole ramp and after it.
        for x in [1.2, 2.0, 2.9, 3.5, 4.0, 6.0] {
            let want = 2.0 + 0.5 + integrate(&k, 1.0, x);
            let got = c.timeline(s(x)).secs();
            assert!((got - want).abs() < 2e-6, "file {x}: {got} vs {want}");
        }
        // Frame exact both ways: every timeline frame shows the file frame the
        // reference says, and source → timeline → source comes back.
        let r = Rate::new(60, 1);
        let mut last = -1;
        for n in 0..600 {
            let t = c.at + r.at(n);
            let src = c.source(t);
            assert!(c.timeline(src) <= t);
            assert_eq!(c.source(c.timeline(src)), src, "frame {n}");
            let f = r.index(src);
            assert!(f >= last, "never backwards");
            last = f;
        }
        // Slowest in the middle: around file time 3 s, each file frame shows four times.
        let at3 = c.timeline(s(3.0));
        let shown: Vec<i64> = (0..8).map(|n| r.index(c.source(at3 + r.at(n)))).collect();
        assert_eq!(shown, [180, 180, 180, 180, 181, 181, 181, 181]);
    }

    #[test]
    fn scaling_keeps_the_shape() {
        let mut k = Keyed::fixed(100.0);
        k.set_key(Time::from_secs(1.0), 50.0);
        k.set_key(Time::from_secs(2.0), 200.0);
        let a = clip(0.0, 0.0, k.clone());
        let b = clip(0.0, 0.0, k.scaled(2.0));
        let (ta, tb) = (a.timeline(Time::from_secs(3.0)), b.timeline(Time::from_secs(3.0)));
        assert!((ta.secs() / 2.0 - tb.secs()).abs() < 1e-8, "twice as fast: half as long");
        assert_eq!(speed_value(5.0), 10.0);
        assert_eq!(speed_value(33.333), 33.33);
    }
}
