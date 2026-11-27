// Placement edits: a clip's position, size and opacity, fixed or through keys.

use crate::project::{Clip, ClipId, Keyed, Placement, Project, Setting};
use crate::time::Time;

/// The part of a clip's file the frame at timeline time `t` shows (held to
/// the clip): a key in it is the key there.
pub(super) fn frame_span(p: &Project, c: &Clip, t: Time) -> (Time, Time) {
    let t = p.rate.snap(t).clamp(c.at, c.end() - p.rate.frame());
    (c.source(t), c.source(t + p.rate.frame()))
}

/// Sets a keyed value at the frame at `t`: its value while it has no keys,
/// else the key on that frame (added at its start if there is none).
pub(super) fn set_keyed(keyed: &mut Keyed, (a, b): (Time, Time), v: f64) {
    if keyed.keys.is_empty() {
        keyed.value = v;
    } else if let Some(k) = keyed.key_in(a, b) {
        keyed.keys[k].1 = v;
    } else {
        keyed.set_key(a, v);
    }
}

/// Adds a key on the frame at `t` with the value there (on the smooth curve if
/// `smooth`), or takes away the one there. Taking the last away keeps its value.
pub(super) fn toggle_keyed(keyed: &mut Keyed, (a, b): (Time, Time), smooth: bool) {
    match keyed.key_in(a, b) {
        Some(n) => {
            let v = keyed.keys[n].1;
            keyed.keys.remove(n);
            if keyed.keys.is_empty() {
                keyed.value = v;
            }
        }
        None => keyed.set_key(a, if smooth { keyed.at_smooth(a) } else { keyed.at(a) }),
    }
}

/// Sets a setting at timeline time `t` (held to the clip): its value while it
/// has no keys, else the key there (added if there is none).
pub fn set_setting(p: &mut Project, id: ClipId, s: Setting, t: Time, v: f64) -> bool {
    let Some(span) = p.clip(id).map(|c| frame_span(p, c, t)) else { return false };
    let Some((tr, k)) = p.find(id) else { return false };
    let (lo, hi) = s.range();
    let keyed = p.tracks[tr].clips[k].placement.get_mut(s);
    let old = keyed.clone();
    set_keyed(keyed, span, v.clamp(lo, hi));
    *keyed != old
}

/// Adds a key at timeline time `t` (held to the clip) with the value there, or
/// takes away the one that is there. Taking the last away keeps its value.
pub fn toggle_key(p: &mut Project, id: ClipId, s: Setting, t: Time) -> bool {
    let Some(span) = p.clip(id).map(|c| frame_span(p, c, t)) else { return false };
    let Some((tr, k)) = p.find(id) else { return false };
    let pl = &mut p.tracks[tr].clips[k].placement;
    let smooth = !pl.straight;
    toggle_keyed(pl.get_mut(s), span, smooth);
    true
}

/// Smooth curves between a clip's keys, or straight lines.
pub fn set_smooth(p: &mut Project, id: ClipId, smooth: bool) -> bool {
    let Some((tr, k)) = p.find(id) else { return false };
    let c = &mut p.tracks[tr].clips[k];
    let changed = c.placement.straight == smooth;
    c.placement.straight = !smooth;
    changed
}

/// Puts the picture back where it normally is: every setting as it was, no keys.
pub fn reset_placement(p: &mut Project, id: ClipId) -> bool {
    let Some((tr, k)) = p.find(id) else { return false };
    let c = &mut p.tracks[tr].clips[k];
    let changed = c.placement != Placement::default();
    c.placement = Placement::default();
    changed
}

/// The timeline times of a clip's keys inside it, the nearest before and after `t`.
pub fn neighbour_keys(p: &Project, id: ClipId, t: Time) -> (Option<Time>, Option<Time>) {
    let Some(c) = p.clip(id) else { return (None, None) };
    let inside = key_times(p, c);
    (inside.iter().rev().find(|&&k| k < t).copied(), inside.iter().find(|&&k| k > t).copied())
}

/// Where a clip's keys (placement's and speed's) are on the timeline, inside
/// it, each once: on the frame showing the key's file time.
pub fn key_times(p: &Project, c: &Clip) -> Vec<Time> {
    let mut v: Vec<Time> = c.placement.key_times().into_iter().chain(c.speed.keys.iter().map(|k| k.0)).collect();
    v.sort();
    v.dedup();
    let on_timeline = v.into_iter().map(|k| p.rate.snap(c.timeline(k)));
    let mut inside: Vec<Time> = on_timeline.filter(|&k| k >= c.at && k < c.end()).collect();
    inside.dedup();
    inside
}

#[cfg(test)]
mod tests {
    use super::super::tests::{project, s};
    use super::super::*;
    use crate::project::{Placement, Setting};

    #[test]
    fn values_then_keys() {
        let (mut p, ids) = project(&[4.0]);
        let c = ids[0];
        assert!(set_setting(&mut p, c, Setting::Size, s(1.0), 0.5));
        assert!(!set_setting(&mut p, c, Setting::Size, s(3.0), 0.5), "no keys: the same value everywhere");
        assert!(set_setting(&mut p, c, Setting::Opacity, s(1.0), -7.0));
        assert_eq!(p.clip(c).unwrap().placement.opacity.value, 0.0, "held to its range");
        // Keys: one at 1 s with the value there, then the slider at 3 s adds another.
        toggle_key(&mut p, c, Setting::X, s(1.0));
        set_setting(&mut p, c, Setting::X, s(3.0), 0.5);
        let pl = &p.clip(c).unwrap().placement;
        assert_eq!(pl.x.keys, vec![(s(1.0), 0.0), (s(3.0), 0.5)]);
        assert_eq!(pl.at(s(2.0)).x, 0.25);
        assert_eq!(neighbour_keys(&p, c, s(2.0)), (Some(s(1.0)), Some(s(3.0))));
        // Taking keys away: the last one leaves its value.
        toggle_key(&mut p, c, Setting::X, s(1.0));
        toggle_key(&mut p, c, Setting::X, s(3.0));
        let x = &p.clip(c).unwrap().placement.x;
        assert_eq!((x.keys.len(), x.value), (0, 0.5));
        p.check().unwrap();
        assert!(reset_placement(&mut p, c));
        assert_eq!(p.clip(c).unwrap().placement, Placement::default());
    }

    #[test]
    fn keys_go_with_the_picture() {
        let (mut p, ids) = project(&[4.0]);
        let c = ids[0];
        toggle_key(&mut p, c, Setting::Size, s(1.0));
        set_setting(&mut p, c, Setting::Size, s(3.0), 0.5);
        // Moved 2 s later: the keys are on the file's time, so they move with it.
        move_clip(&mut p, c, s(2.0));
        assert_eq!(neighbour_keys(&p, c, s(4.0)), (Some(s(3.0)), Some(s(5.0))));
        // Split in the middle of the change: both parts carry on from the same size.
        let right = split(&mut p, s(4.0))[0];
        let at = |id, t: f64| {
            let c = p.clip(id).unwrap();
            c.placement.at(c.source(s(t))).size
        };
        assert_eq!(at(c, 4.0 - 1.0 / 60.0), at(right, 4.0 - 1.0 / 60.0));
        assert_eq!(at(right, 4.0), 0.75);
        p.check().unwrap();
    }
}
