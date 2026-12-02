// Keys set by hand from the live game: put on the timeline at the playhead, into a shot by hand or as a new one.

use super::shots::{insert_exact, Kind, Shot, GAP};
use srl_runner::camera::CameraKey;

/// How close to a key's time setting another replaces it (seconds).
const SAME: f64 = 0.05;
/// A new shot by hand eases this long from what is before it, and into the next shot.
const NEW_EASE: f64 = 0.7;

/// Puts `key` (a free key, its `t` the playhead) on the timeline; returns the shot it went into.
/// The camera holds its last key until the shot ends: it never drifts back to the player's view
/// unless a shot there says so (the Player's view button).
/// - In a shot by hand, at one of its keys: in its place.
/// - Between its keys, or after its last one inside it: one more on the way (the hold after it
///   moves to the new last key).
/// - Just after its end, before anything else: the shot travels on to it and ends there.
/// - Else: a new shot by hand from the key, held until the next shot (easing into it) or the end.
pub(crate) fn set_key(shots: &mut Vec<Shot>, key: CameraKey, run: f64, around: Kind) -> usize {
    let t = key.t.clamp(0.0, run);
    let key = CameraKey { t, ..key };
    let next_from = |shots: &[Shot], i: usize| shots.get(i + 1).map_or(run, |n| n.from);
    let hit = shots
        .iter()
        .enumerate()
        .position(|(i, s)| s.kind() == Kind::Free && s.from - SAME <= t && t <= next_from(shots, i) - GAP);
    if let Some(i) = hit {
        let s = &mut shots[i];
        let held = held(s);
        let last = if held { s.mid.last().map_or(s.from, |m| m.t) } else { s.to };
        if (t - s.from).abs() < SAME {
            s.a = CameraKey { t: s.from, ..key };
        } else if let Some(m) = s.mid.iter_mut().find(|m| (m.t - t).abs() < SAME) {
            *m = key;
        } else if !held && (t - s.to).abs() < SAME {
            s.b = CameraKey { t: s.to, ..key };
        } else if t <= last || (held && t < s.to - SAME) {
            s.mid.push(key);
            s.mid.sort_by(|a, b| a.t.total_cmp(&b.t));
        } else {
            // Past its end: on to the key, the shot ending there.
            if !held {
                let old_end = std::mem::replace(&mut s.b, key.clone());
                s.mid.push(CameraKey { t: s.to, ..old_end });
            }
            s.b = key;
            s.to = t;
            return i;
        }
        if held {
            s.b = CameraKey { t: s.to, ..last_key(s).clone() };
        }
        return i;
    }
    let next = shots.iter().find(|s| s.from > t + SAME).map(|s| s.from);
    let to = next.map_or(run, |n| (n - NEW_EASE).max(t + 0.1).min(n));
    insert_exact(shots, Kind::Free, t, to, NEW_EASE, run, around);
    let i = shots.iter().position(|s| s.kind() == Kind::Free && s.from == t).unwrap_or(0);
    shots[i].a = key.clone();
    shots[i].b = CameraKey { t: to, ..key };
    i
}

/// The last key a shot by hand travels to (its start when it has none between).
pub(crate) fn last_key(s: &Shot) -> &CameraKey {
    s.mid.last().unwrap_or(&s.a)
}

/// A shot by hand whose end holds its last key (its end is not a key of its own).
pub(crate) fn held(s: &Shot) -> bool {
    CameraKey { t: 0.0, ..last_key(s).clone() } == CameraKey { t: 0.0, ..s.b.clone() }
}

/// The key of shot `s` nearest the time `t` (the one the column shows and changes): 0 its start,
/// 1.. its keys between, then its end.
pub(crate) fn nearest(s: &Shot, t: f64) -> usize {
    let times = times(s);
    (0..times.len()).min_by(|&a, &b| (times[a] - t).abs().total_cmp(&(times[b] - t).abs())).unwrap_or(0)
}

/// A shot's key times: its start, its keys by hand, its end (unless it holds the last key).
pub(crate) fn times(s: &Shot) -> Vec<f64> {
    let mut v = vec![s.from];
    v.extend(s.mid.iter().map(|m| m.t));
    if s.to > s.from && !held(s) {
        v.push(s.to);
    }
    v
}

/// Key `k` of shot `s` (as `nearest` counts them).
pub(crate) fn key(s: &Shot, k: usize) -> &CameraKey {
    match k {
        0 => &s.a,
        k if k <= s.mid.len() => &s.mid[k - 1],
        _ => &s.b,
    }
}

/// Changes key `k` of shot `s` (a held key: both its ends).
pub(crate) fn edit_key(s: &mut Shot, k: usize, f: impl Fn(&mut CameraKey)) {
    let both = held(s);
    match k {
        0 => f(&mut s.a),
        k if k <= s.mid.len() => f(&mut s.mid[k - 1]),
        _ => f(&mut s.b),
    }
    if both {
        s.b = CameraKey { t: s.b.t, ..last_key(s).clone() };
    }
}

/// Takes key `k` out of shot `i` (by hand): its first, and the shot starts at its next key (the
/// camera eases into it from what is before, over the longer gap); a key between goes; its last, and
/// its end holds the key before. Its only key: the shot goes.
pub(crate) fn remove_key(shots: &mut Vec<Shot>, i: usize, k: usize) {
    let n = times(&shots[i]).len();
    if n <= 1 {
        super::shots::remove(shots, i);
        return;
    }
    let s = &mut shots[i];
    let was_held = held(s);
    if k == 0 {
        // Its next key: one between, else its end (the shot then a moment there).
        let next = if s.mid.is_empty() { s.b.clone() } else { s.mid.remove(0) };
        s.from = next.t;
        s.a = next;
        return;
    } else if k <= s.mid.len() {
        s.mid.remove(k - 1);
    }
    if was_held || k > s.mid.len() {
        s.b = CameraKey { t: s.to, ..last_key(s).clone() };
    }
}

/// Keys dragged on the timeline stay at least this far apart (seconds).
const APART: f64 = 0.1;

/// Moves key `k` of shot `i` (by hand) by `by` seconds, never past the keys either side. Its first
/// key is the shot's start and its last (unless held to the end) its end: those move the edge, as
/// dragging it does. Returns the key's new time.
pub(crate) fn move_key(shots: &mut [Shot], i: usize, k: usize, by: f64, run: f64) -> f64 {
    let t = times(&shots[i]);
    let Some(&at) = t.get(k) else { return 0.0 };
    let s = &shots[i];
    let lo = if k > 0 { t[k - 1] + APART } else { f64::NEG_INFINITY };
    // The last key of a shot held to its end stays inside it.
    let hi = t.get(k + 1).copied().unwrap_or(if held(s) { s.to } else { f64::INFINITY }) - APART;
    let by = by.clamp(lo - at, (hi - at).max(lo - at));
    if k == 0 {
        super::shots::drag(shots, i, -1, by, run);
        shots[i].a.t = shots[i].from;
        return shots[i].from;
    }
    let s = &mut shots[i];
    if k <= s.mid.len() {
        s.mid[k - 1].t = at + by;
        return at + by;
    }
    super::shots::drag(shots, i, 1, by, run);
    shots[i].b.t = shots[i].to;
    shots[i].to
}

#[cfg(test)]
mod tests {
    use super::*;
    use srl_runner::camera::Preset;

    fn key(t: f64, yaw: f64) -> CameraKey {
        CameraKey { yaw, ..CameraKey::new(t, Preset::Free) }
    }

    #[test]
    fn keys_move_between_their_neighbours() {
        let mut s = vec![];
        for (t, yaw) in [(3.0, 10.0), (5.0, 20.0), (7.0, 30.0)] {
            set_key(&mut s, key(t, yaw), 12.0, Kind::Player);
        }
        // A key between: as far as the next one allows, its view kept.
        assert_eq!(move_key(&mut s, 1, 1, 5.0, 12.0), 6.9);
        assert_eq!((times(&s[1]), s[1].mid[0].yaw), (vec![3.0, 6.9, 7.0], 20.0));
        // The last, held to the end: stays inside the shot.
        assert_eq!(move_key(&mut s, 1, 2, 9.0, 12.0), 11.9);
        assert_eq!((s[1].to, s[1].b.yaw), (12.0, 30.0));
        // The first: the shot's start with it, up to the ease from the shot before.
        assert_eq!(move_key(&mut s, 1, 0, -0.5, 12.0), 2.5);
        assert_eq!((s[1].from, s[1].a.t, s[1].a.yaw), (2.5, 2.5, 10.0));
        assert_eq!(move_key(&mut s, 1, 0, -5.0, 12.0), s[0].to + super::super::shots::GAP);
    }

    #[test]
    fn keys_come_out_one_by_one() {
        let mut s = vec![];
        for (t, yaw) in [(3.0, 10.0), (5.0, 20.0), (7.0, 30.0)] {
            set_key(&mut s, key(t, yaw), 12.0, Kind::Player);
        }
        // A key between: gone, the hold still the last key.
        remove_key(&mut s, 1, 1);
        assert_eq!((times(&s[1]), s[1].b.yaw, s[1].to), (vec![3.0, 7.0], 30.0, 12.0));
        // The last: the end holds the one before.
        remove_key(&mut s, 1, 1);
        assert_eq!((times(&s[1]), s[1].b.yaw), (vec![3.0], 10.0));
        // The only one: the shot goes, the player's view all the way.
        remove_key(&mut s, 1, 0);
        assert!(s.iter().all(|x| x.kind() == Kind::Player));
        // The first: gone, the shot starting at the next key (eased into from the player's view before).
        let mut s = vec![];
        set_key(&mut s, key(3.0, 10.0), 12.0, Kind::Player);
        set_key(&mut s, key(5.0, 20.0), 12.0, Kind::Player);
        let before = s[0].to;
        remove_key(&mut s, 1, 0);
        assert_eq!((s[1].from, times(&s[1]), s[1].a.yaw, s[1].b.yaw), (5.0, vec![5.0], 20.0, 20.0));
        assert_eq!(s[0].to, before);
        // A shot by hand ending on its own last key: its first out, a moment at that key.
        let mut s = vec![Shot { from: 3.0, to: 5.0, a: key(3.0, 10.0), b: key(5.0, 20.0), mid: vec![] }];
        assert!(!held(&s[0]));
        remove_key(&mut s, 0, 0);
        assert_eq!((s[0].from, s[0].to, times(&s[0]), s[0].a.yaw), (5.0, 5.0, vec![5.0], 20.0));
    }

    #[test]
    fn keys_build_a_shot_by_hand() {
        let mut s = vec![];
        let i = set_key(&mut s, key(3.0, 10.0), 12.0, Kind::Player);
        // A new shot held to the end, the player's view only before it.
        assert_eq!((s.len(), i, s[i].from, s[i].to, s[i].b.yaw), (2, 1, 3.0, 12.0, 10.0));
        assert_eq!(times(&s[1]), [3.0]);
        // Later in it: one more key, held on to the end.
        set_key(&mut s, key(5.0, 20.0), 12.0, Kind::Player);
        assert_eq!((s[1].to, times(&s[1]), s[1].b.yaw), (12.0, vec![3.0, 5.0], 20.0));
        // Between keys: one more on the way; on a key: in its place (the hold follows the last).
        set_key(&mut s, key(4.0, 15.0), 12.0, Kind::Player);
        set_key(&mut s, key(5.0, 25.0), 12.0, Kind::Player);
        assert_eq!(times(&s[1]), [3.0, 4.0, 5.0]);
        assert_eq!((s[1].mid[1].yaw, s[1].b.yaw), (25.0, 25.0));
        // Changing the last key changes the hold too.
        edit_key(&mut s[1], 2, |k| k.yaw = 30.0);
        assert_eq!(s[1].b.yaw, 30.0);
        // As job keys and back: the same shot.
        let back = super::super::shots::shots(&super::super::shots::camera(&s));
        assert_eq!(back, s);
        assert_eq!(nearest(&s[1], 4.1), 1);
    }

    #[test]
    fn a_new_shot_holds_until_the_next() {
        let mut s = vec![];
        insert_exact(&mut s, Kind::Chase, 8.0, 10.0, 0.5, 12.0, Kind::Player);
        let i = set_key(&mut s, key(3.0, 10.0), 12.0, Kind::Player);
        // Held up to the chase, easing into it; nothing of the player's view between.
        assert_eq!((s[i].from, s[i].to), (3.0, 8.0 - NEW_EASE));
        assert_eq!(s[i + 1].kind(), Kind::Chase);
    }
}
