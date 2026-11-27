// Where a clip's picture goes and how much of it shows: position, size and
// opacity, each fixed or changing over time through keys (keyframes).

use crate::time::Time;

/// One of a clip's settings that can change over time.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Setting {
    /// Across, from where the picture normally is: a share of the video's width (0.25: a quarter to the right).
    X,
    /// Down, a share of the video's height.
    Y,
    /// 1: as it normally is (the whole video for a video clip); 0.5 half as wide and high; 2 zoomed in.
    Size,
    /// 1: solid; 0: not there.
    Opacity,
}

impl Setting {
    pub const ALL: [Setting; 4] = [Setting::X, Setting::Y, Setting::Size, Setting::Opacity];

    pub fn default_value(self) -> f64 {
        match self {
            Setting::X | Setting::Y => 0.0,
            Setting::Size | Setting::Opacity => 1.0,
        }
    }

    /// The values it can have.
    pub fn range(self) -> (f64, f64) {
        match self {
            Setting::X | Setting::Y => (-1.0, 1.0),
            Setting::Size => (0.05, 4.0),
            Setting::Opacity => (0.0, 1.0),
        }
    }

    /// Its name in the project file.
    pub fn name(self) -> &'static str {
        match self {
            Setting::X => "x",
            Setting::Y => "y",
            Setting::Size => "size",
            Setting::Opacity => "opacity",
        }
    }
}

/// A setting's value, or the keys it moves through: (time in the clip's file,
/// value), sorted, one per time. Between keys straight lines, or a smooth
/// curve (`at_smooth`); before the first and after the last it holds. Keys are on the file's time, so trimming or
/// moving a clip keeps the motion with the picture, and a split's two parts
/// carry on exactly where the motion was.
#[derive(Clone, PartialEq, Debug)]
pub struct Keyed {
    /// Used while there are no keys.
    pub value: f64,
    pub keys: Vec<(Time, f64)>,
}

impl Keyed {
    pub fn fixed(value: f64) -> Keyed {
        Keyed { value, keys: vec![] }
    }

    /// The value at time `t` of the clip's file.
    pub fn at(&self, t: Time) -> f64 {
        let k = self.keys.partition_point(|&(at, _)| at <= t);
        match (k.checked_sub(1).map(|i| self.keys[i]), self.keys.get(k)) {
            (None, None) => self.value,
            (Some((_, v)), None) | (None, Some(&(_, v))) => v,
            (Some((a, va)), Some(&(b, vb))) => va + (vb - va) * (t - a).0 as f64 / (b - a).0 as f64,
        }
    }

    /// The value at time `t`, on a smooth curve through the keys: it eases out
    /// of the first and into the last, flows through those between without
    /// stopping, and never goes past a key's value (it stops at a key where the
    /// motion turns back). A monotone cubic (Fritsch and Butland's slopes).
    pub fn at_smooth(&self, t: Time) -> f64 {
        let k = self.keys.partition_point(|&(at, _)| at <= t);
        if k == 0 || k == self.keys.len() {
            return self.at(t);
        }
        let x = |i: usize| self.keys[i].0 .0 as f64;
        let v = |i: usize| self.keys[i].1;
        let slope = |i: usize| (v(i + 1) - v(i)) / (x(i + 1) - x(i));
        // How fast it moves through key i (none at the first and last).
        let through = |i: usize| -> f64 {
            if i == 0 || i == self.keys.len() - 1 {
                return 0.0;
            }
            let (d0, d1) = (slope(i - 1), slope(i));
            if d0 * d1 <= 0.0 {
                return 0.0;
            }
            let (h0, h1) = (x(i) - x(i - 1), x(i + 1) - x(i));
            3.0 * (h0 + h1) / ((2.0 * h1 + h0) / d0 + (h1 + 2.0 * h0) / d1)
        };
        let (a, b) = (k - 1, k);
        let h = x(b) - x(a);
        let u = (t.0 as f64 - x(a)) / h;
        let (u2, u3) = (u * u, u * u * u);
        (2.0 * u3 - 3.0 * u2 + 1.0) * v(a)
            + (u3 - 2.0 * u2 + u) * h * through(a)
            + (-2.0 * u3 + 3.0 * u2) * v(b)
            + (u3 - u2) * h * through(b)
    }

    /// The key at `t`, if there is one.
    pub fn key_at(&self, t: Time) -> Option<usize> {
        self.keys.iter().position(|&(at, _)| at == t)
    }

    /// The first key from file time `a` up to (not including) `b`: the one a
    /// frame showing that part of the file is on.
    pub fn key_in(&self, a: Time, b: Time) -> Option<usize> {
        let k = self.keys.partition_point(|&(at, _)| at < a);
        (k < self.keys.len() && self.keys[k].0 < b.max(a + Time(1))).then_some(k)
    }

    /// Sets the key at `t` (adding it if there is none).
    pub fn set_key(&mut self, t: Time, v: f64) {
        match self.keys.binary_search_by_key(&t, |&(at, _)| at) {
            Ok(k) => self.keys[k].1 = v,
            Err(k) => self.keys.insert(k, (t, v)),
        }
    }
}

/// The values of a clip's settings at one moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub opacity: f64,
}

impl Place {
    /// Where it normally is, as it normally is (opacity aside).
    pub fn is_home(&self) -> bool {
        self.x == 0.0 && self.y == 0.0 && self.size == 1.0
    }
}

/// A clip's position, size and opacity.
#[derive(Clone, PartialEq, Debug)]
pub struct Placement {
    pub x: Keyed,
    pub y: Keyed,
    pub size: Keyed,
    pub opacity: Keyed,
    /// Straight lines between keys instead of smooth curves (projects before
    /// smoothing came, version 9, keep the motion they had).
    pub straight: bool,
}

impl Default for Placement {
    fn default() -> Placement {
        Placement {
            x: Keyed::fixed(0.0),
            y: Keyed::fixed(0.0),
            size: Keyed::fixed(1.0),
            opacity: Keyed::fixed(1.0),
            straight: false,
        }
    }
}

impl Placement {
    pub fn get(&self, s: Setting) -> &Keyed {
        match s {
            Setting::X => &self.x,
            Setting::Y => &self.y,
            Setting::Size => &self.size,
            Setting::Opacity => &self.opacity,
        }
    }

    pub fn get_mut(&mut self, s: Setting) -> &mut Keyed {
        match s {
            Setting::X => &mut self.x,
            Setting::Y => &mut self.y,
            Setting::Size => &mut self.size,
            Setting::Opacity => &mut self.opacity,
        }
    }

    /// The values at time `t` of the clip's file.
    pub fn at(&self, t: Time) -> Place {
        let v = |k: &Keyed| if self.straight { k.at(t) } else { k.at_smooth(t) };
        Place { x: v(&self.x), y: v(&self.y), size: v(&self.size), opacity: v(&self.opacity) }
    }

    pub fn has_keys(&self) -> bool {
        Setting::ALL.iter().any(|&s| !self.get(s).keys.is_empty())
    }

    /// Every key's time, each once, sorted.
    pub fn key_times(&self) -> Vec<Time> {
        let mut v: Vec<Time> = Setting::ALL.iter().flat_map(|&s| self.get(s).keys.iter().map(|k| k.0)).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Values in range, keys sorted and one per time.
    pub fn check(&self) -> Result<(), String> {
        for s in Setting::ALL {
            let k = self.get(s);
            let (lo, hi) = s.range();
            let ok = |v: f64| v.is_finite() && (lo..=hi).contains(&v);
            if !ok(k.value) || !k.keys.iter().all(|&(_, v)| ok(v)) {
                return Err(format!("its {} is out of range", s.name()));
            }
            if k.keys.windows(2).any(|w| w[0].0 >= w[1].0) {
                return Err(format!("its {} keys are out of order", s.name()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_blend_in_straight_lines_and_hold() {
        let s = Time::from_secs;
        let mut k = Keyed::fixed(0.3);
        assert_eq!(k.at(s(5.0)), 0.3);
        k.set_key(s(2.0), 1.0);
        k.set_key(s(1.0), 0.0);
        assert_eq!(k.keys, vec![(s(1.0), 0.0), (s(2.0), 1.0)]);
        assert_eq!(k.at(s(0.0)), 0.0, "held before the first");
        assert_eq!(k.at(s(1.25)), 0.25);
        assert_eq!(k.at(s(2.0)), 1.0);
        assert_eq!(k.at(s(9.0)), 1.0, "held after the last");
        k.set_key(s(2.0), 0.5);
        assert_eq!((k.keys.len(), k.at(s(1.5))), (2, 0.25), "the same time replaces");
        assert_eq!(k.key_at(s(1.0)), Some(0));
        let mut p = Placement { opacity: k, ..Placement::default() };
        p.x.set_key(s(1.5), 0.1);
        assert_eq!(p.key_times(), vec![s(1.0), s(1.5), s(2.0)]);
        assert!(p.check().is_ok());
        p.opacity.value = 2.0;
        assert!(p.check().is_err());
    }

    #[test]
    fn smooth_eases_flows_and_never_overshoots() {
        let s = Time::from_secs;
        let mut k = Keyed::fixed(0.0);
        k.set_key(s(0.0), 0.0);
        k.set_key(s(1.0), 1.0);
        // Two keys: slow at both ends, the same middle.
        assert!(k.at_smooth(s(0.1)) < k.at(s(0.1)) / 2.0);
        assert!(k.at_smooth(s(0.9)) > 1.0 - (1.0 - k.at(s(0.9))) / 2.0);
        assert!((k.at_smooth(s(0.5)) - 0.5).abs() < 1e-9);
        assert_eq!((k.at_smooth(s(-1.0)), k.at_smooth(s(1.0)), k.at_smooth(s(2.0))), (0.0, 1.0, 1.0));
        // A key on the way: it keeps moving through it.
        k.set_key(s(2.0), 2.0);
        let step = |t: f64| k.at_smooth(s(t + 0.01)) - k.at_smooth(s(t));
        assert!(step(1.0) > 0.009, "moves through the middle key");
        // A key where it turns back: it stops there, never past it.
        k.set_key(s(3.0), 0.5);
        let most = (0..=300).map(|i| k.at_smooth(s(i as f64 / 100.0))).fold(f64::MIN, f64::max);
        assert!((most - 2.0).abs() < 1e-9, "{most}");
        let p = Placement { size: k, ..Placement::default() };
        assert!(p.has_keys() && p.at(s(0.1)).size < 0.1);
        assert!((Placement { straight: true, ..p }.at(s(0.1)).size - 0.1).abs() < 1e-9);
    }
}
