// How much of each clip shows (and sounds) at any moment: its fades and the
// crossfades joining it to its neighbours.

use super::{Clip, Project};
use crate::time::Time;

/// 0 to 1 smoothly (not a straight line): fades and crossfades. Two that cross
/// add up to 1.
pub fn ramp(x: f64) -> f32 {
    let x = x.clamp(0.0, 1.0);
    (x * x * (3.0 - 2.0 * x)) as f32
}

/// Where a clip shows and how much, fades and crossfades together (`Project::presence`).
#[derive(Clone, Copy, Debug)]
pub struct Presence<'a> {
    pub clip: &'a Clip,
    /// The crossfade in from the clip before: (start, length).
    pub cross_in: Option<(Time, Time)>,
    /// The crossfade out into the clip after.
    pub cross_out: Option<(Time, Time)>,
}

impl Presence<'_> {
    /// From the start of its crossfade in to the end of its crossfade out.
    pub fn span(&self) -> (Time, Time) {
        let c = &self.clip;
        (self.cross_in.map_or(c.at, |x| x.0), self.cross_out.map_or(c.end(), |x| x.0 + x.1))
    }

    /// How much of it shows (or sounds, before its volume) at `t`: 0 to 1.
    pub fn weight(&self, t: Time) -> f32 {
        let (a, b) = self.span();
        if t < a || t >= b {
            return 0.0;
        }
        let x = |(s, l): (Time, Time)| (t - s).0 as f64 / l.0 as f64;
        let mut w = self.clip.fade(t - self.clip.at);
        if let Some(i) = self.cross_in.filter(|i| t < i.0 + i.1) {
            w *= ramp(x(i));
        }
        if let Some(o) = self.cross_out.filter(|o| t >= o.0) {
            w *= 1.0 - ramp(x(o));
        }
        w
    }
}

impl Project {
    /// A crossfade's two halves on the project's frames: before the cut, after it.
    pub fn halves(&self, crossfade: Time) -> (Time, Time) {
        let lead = self.rate.at(self.rate.index(crossfade) / 2);
        (lead, crossfade - lead)
    }

    /// Clip `k` of track `t` with its crossfades in and out.
    pub fn presence(&self, t: usize, k: usize) -> Presence<'_> {
        let clips = &self.tracks[t].clips;
        let c = &clips[k];
        let window = |x: &Clip| {
            let (lead, _) = self.halves(x.crossfade);
            (x.at - lead, x.crossfade)
        };
        let cross_in = (c.crossfade > Time::ZERO).then(|| window(c));
        let cross_out = clips.get(k + 1).filter(|n| n.crossfade > Time::ZERO).map(window);
        Presence { clip: c, cross_in, cross_out }
    }

    /// The clips of track `t` showing at `time`, with how much of each.
    pub fn showing(&self, t: usize, time: Time) -> Vec<(&Clip, f32)> {
        let clips = &self.tracks[t].clips;
        // Only the last clip to start by `time`, the one before it (crossfading
        // out) and the one after it (crossfading in) can show.
        let k = clips.partition_point(|c| c.at <= time);
        (k.saturating_sub(2)..(k + 1).min(clips.len()))
            .map(|k| self.presence(t, k))
            .filter(|p| p.span().0 <= time && time < p.span().1)
            .map(|p| (p.clip, p.weight(time)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::media;

    #[test]
    fn crossfade_weights_add_up() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        let b = p.add_media(media("b", 4.0));
        crate::edit::add(&mut p, a, None);
        crate::edit::add(&mut p, b, None);
        let id = p.tracks[0].clips[1].id;
        crate::edit::set_crossfade(&mut p, id, Time::from_secs(1.0));
        // Room made: each clip lost half a second at the cut, which is now at 3.5.
        let cut = p.tracks[0].clips[1].at;
        assert_eq!(cut, Time::from_secs(3.5));
        assert_eq!(p.presence(0, 0).span(), (Time::ZERO, Time::from_secs(4.0)));
        assert_eq!(p.presence(0, 1).span().0, Time::from_secs(3.0));
        for s in [2.9, 3.0, 3.25, 3.5, 3.75, 3.99, 4.0] {
            let w: Vec<f32> = p.showing(0, Time::from_secs(s)).iter().map(|x| x.1).collect();
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "{s}: {w:?}");
        }
        let mid = p.showing(0, Time::from_secs(3.5));
        assert_eq!(mid.len(), 2);
        assert!((mid[0].1 - 0.5).abs() < 1e-6, "halfway: both pictures half");
        assert_eq!(p.showing(0, Time::from_secs(4.0)).len(), 1);
        p.check().unwrap();
    }
}
