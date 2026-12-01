// The Camera page's timeline time ("lane time"): the run's own seconds with each freeze laid out at its
// length at its moment. The shots and the playhead live in it, so a freeze's camera is shots like any other;
// the job keeps the run's time, a key in a freeze as its moment plus seconds into it (`CameraKey::freeze`).

use super::shots::Shot;
use super::slow::Section;
use srl_runner::camera::{Camera, CameraKey};

const SAME: f64 = 1e-6;

fn freezes(sections: &[Section]) -> impl Iterator<Item = &Section> {
    sections.iter().filter(|s| s.is_freeze())
}

/// Lane time at the run's `t`, `into` seconds into a freeze there.
pub(crate) fn u_of(sections: &[Section], t: f64, into: f64) -> f64 {
    let before: f64 = freezes(sections).filter(|s| s.from < t - SAME).map(|s| s.freeze).sum();
    let inside = freezes(sections).find(|s| (s.from - t).abs() < SAME).map_or(0.0, |s| into.clamp(0.0, s.freeze));
    t + before + inside
}

/// The run's time at lane time `u`, and how far into a freeze there (0 outside one).
pub(crate) fn at(sections: &[Section], u: f64) -> (f64, f64) {
    let mut before = 0.0;
    for s in freezes(sections) {
        let start = s.from + before;
        if u < start + SAME {
            break;
        }
        if u <= start + s.freeze + SAME {
            return (s.from, (u - start).min(s.freeze));
        }
        before += s.freeze;
    }
    (u - before, 0.0)
}

/// The timeline's whole length.
pub(crate) fn length(sections: &[Section], run: f64) -> f64 {
    run + freezes(sections).map(|s| s.freeze).sum::<f64>()
}

/// The job's keys from keys in lane time.
pub(crate) fn job(camera: Camera, sections: &[Section]) -> Camera {
    let keys = camera
        .keys
        .into_iter()
        .map(|k| {
            let (t, freeze) = at(sections, k.t);
            CameraKey { t, freeze, ..k }
        })
        .collect();
    Camera { keys }
}

/// Keys in lane time from the job's.
pub(crate) fn of_job(camera: &Camera, sections: &[Section]) -> Camera {
    let keys = camera.keys.iter().map(|k| CameraKey { t: u_of(sections, k.t, k.freeze), freeze: 0.0, ..k.clone() });
    Camera { keys: keys.collect() }
}

/// The shots kept on the run where the freezes changed from `old` to `new`: what is in a freeze moves
/// with it and stretches or squeezes with its length (an orbit filling it still does, and shortening
/// then lengthening gives it back), the rest stays at its moment of the run; a freeze taken away takes
/// its time.
pub(crate) fn follow(shots: &mut [Shot], old: &[Section], new: &[Section]) {
    let paired = old.len() == new.len();
    let moved = |u: f64| -> f64 {
        let (t, into) = at(old, u);
        let Some(i) = old.iter().position(|s| s.is_freeze() && (s.from - t).abs() < SAME) else {
            return u_of(new, t, 0.0);
        };
        let now = if paired { new.get(i) } else { new.iter().find(|s| (s.from - t).abs() < SAME) };
        match now.filter(|s| s.is_freeze()) {
            Some(s) => u_of(new, s.from, into * s.freeze / old[i].freeze),
            None => u_of(new, t, 0.0),
        }
    };
    for s in shots.iter_mut() {
        s.from = moved(s.from);
        s.to = moved(s.to).max(s.from);
        for m in &mut s.mid {
            m.t = moved(m.t);
        }
        let (from, to) = (s.from, s.to);
        s.mid.retain(|m| m.t > from && m.t < to);
    }
    shots.sort_by(|a, b| a.from.total_cmp(&b.from));
}

#[cfg(test)]
mod tests {
    use super::super::shots::{self, Kind};
    use super::super::slow;
    use super::*;
    use srl_runner::camera::Preset;

    #[test]
    fn lane_time_both_ways() {
        let mut list = vec![];
        slow::add_freeze(&mut list, 2.0);
        slow::add_freeze(&mut list, 5.0);
        let len = list[0].freeze;
        assert_eq!(u_of(&list, 1.0, 0.0), 1.0);
        assert_eq!(u_of(&list, 2.0, 1.0), 3.0);
        assert_eq!(u_of(&list, 3.0, 0.0), 3.0 + len);
        assert_eq!(at(&list, 3.0), (2.0, 1.0));
        assert_eq!(at(&list, 3.0 + len), (3.0, 0.0));
        assert_eq!(at(&list, 5.0 + len + 0.5), (5.0, 0.5));
        assert_eq!(length(&list, 10.0), 10.0 + 2.0 * len);
        // Keys: a chase across the first freeze, an orbit inside it.
        let lane = Camera {
            keys: vec![
                CameraKey::new(0.0, Preset::Chase),
                CameraKey::new(2.5, Preset::Orbit),
                CameraKey::new(4.0, Preset::Orbit),
                CameraKey::new(6.0, Preset::Chase),
            ],
        };
        let j = job(lane.clone(), &list);
        let at: Vec<(f64, f64)> = j.keys.iter().map(|k| (k.t, k.freeze)).collect();
        assert_eq!(at, [(0.0, 0.0), (2.0, 0.5), (2.0, 2.0), (6.0 - len, 0.0)]);
        assert_eq!(of_job(&j, &list), lane);
    }

    #[test]
    fn shots_in_a_freeze_move_with_it() {
        let mut old = vec![];
        slow::add_freeze(&mut old, 2.0);
        let mut s = vec![];
        shots::insert_exact(&mut s, Kind::Orbit, 2.5, 4.0, 0.3, length(&old, 10.0), Kind::Chase);
        let end = s.last().unwrap().to;
        let mut new = old.clone();
        slow::drag_section(&mut new, 0, 0, 1.0, 10.0);
        follow(&mut s, &old, &new);
        let orbit = s.iter().find(|x| x.kind() == Kind::Orbit).unwrap();
        assert_eq!((orbit.from, orbit.to), (3.5, 5.0));
        // After the freeze: the same moment of the run.
        assert_eq!(s.last().unwrap().to, end);
        // Shortened to half and back: squeezed into it, then as it was (nothing cut off at the end).
        let mut half = new.clone();
        half[0].freeze = new[0].freeze / 2.0;
        let before = s.clone();
        follow(&mut s, &new, &half);
        let orbit = s.iter().find(|x| x.kind() == Kind::Orbit).unwrap();
        assert!(orbit.to - orbit.from > 0.5, "{orbit:?}");
        follow(&mut s, &half, &new);
        for (a, b) in s.iter().zip(&before) {
            assert!((a.from - b.from).abs() < 1e-9 && (a.to - b.to).abs() < 1e-9, "{a:?} {b:?}");
        }
        // The freeze taken away: what was in it is at its moment.
        follow(&mut s, &new, &[]);
        let orbit = s.iter().find(|x| x.kind() == Kind::Orbit).unwrap();
        assert_eq!((orbit.from, orbit.to), (3.0, 3.0));
    }
}
