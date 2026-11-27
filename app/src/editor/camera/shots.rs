// The Camera page's model: shots (blocks of one camera) and slow-motion sections, read from and written as the job's camera and speed keys.

use super::free;
use super::slow::{add_section, Section};
use srl_runner::camera::{Camera, CameraKey, Preset, Speed};

/// A queue item's camera and speed keys, as a job file has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shots {
    pub(crate) camera: Camera,
    pub(crate) speed: Speed,
}

/// What a shot shows; side-on is a chase from the side; by hand: keys set from the live game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Player,
    Chase,
    Orbit,
    Side,
    Free,
}

impl Kind {
    pub(crate) const ALL: [Kind; 5] = [Kind::Player, Kind::Chase, Kind::Orbit, Kind::Side, Kind::Free];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Player => "Player's view",
            Kind::Chase => "Chase",
            Kind::Orbit => "Orbit",
            Kind::Side => "Side-on",
            Kind::Free => "By hand",
        }
    }

    pub(crate) fn of(k: &CameraKey) -> Kind {
        match k.preset {
            Preset::FirstPerson => Kind::Player,
            Preset::Orbit => Kind::Orbit,
            Preset::Chase if (45.0..=135.0).contains(&k.angle.rem_euclid(180.0)) => Kind::Side,
            Preset::Chase => Kind::Chase,
            Preset::Free => Kind::Free,
        }
    }

    /// A key of this kind with the job file's defaults (side-on: from the player's left).
    pub(crate) fn key(self, t: f64) -> CameraKey {
        let preset = match self {
            Kind::Player => Preset::FirstPerson,
            Kind::Orbit => Preset::Orbit,
            Kind::Chase | Kind::Side => Preset::Chase,
            Kind::Free => Preset::Free,
        };
        let mut k = CameraKey::new(t, preset);
        if self == Kind::Side {
            k.angle = 90.0;
        }
        k
    }
}

/// One camera held from `from` to `to` (seconds of the run's part); between shots the camera eases.
/// `a` is its key at the start, `b` at the end (the same unless read from a job that changes them);
/// `mid`: a shot by hand's keys between them, rising (the camera travels through them).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shot {
    pub(crate) from: f64,
    pub(crate) to: f64,
    pub(crate) a: CameraKey,
    pub(crate) b: CameraKey,
    pub(crate) mid: Vec<CameraKey>,
}

impl Shot {
    pub(crate) fn kind(&self) -> Kind {
        Kind::of(&self.a)
    }
}

/// The shortest ease between two shots, and the shortest shot dragged.
pub(crate) const GAP: f64 = 0.05;

/// Shots from camera keys: two keys of one kind in a row are a shot; a key alone is a moment;
/// keys by hand in a row are all one shot.
pub(crate) fn shots(c: &Camera) -> Vec<Shot> {
    let k = &c.keys;
    let mut out = vec![];
    let mut i = 0;
    while i < k.len() {
        let mut last = i + usize::from(k.get(i + 1).is_some_and(|b| Kind::of(b) == Kind::of(&k[i])));
        if Kind::of(&k[i]) == Kind::Free {
            while k.get(last + 1).is_some_and(|b| Kind::of(b) == Kind::Free) {
                last += 1;
            }
        }
        let (a, b) = (&k[i], &k[last]);
        let mid = if last > i + 1 { k[i + 1..last].to_vec() } else { vec![] };
        out.push(Shot { from: a.t, to: b.t, a: a.clone(), b: b.clone(), mid });
        i = last + 1;
    }
    out
}

/// Camera keys from shots (rising: shots never overlap).
pub(crate) fn camera(shots: &[Shot]) -> Camera {
    let mut keys: Vec<CameraKey> = vec![];
    for s in shots {
        let mut push = |mut k: CameraKey, t: f64| {
            k.t = t;
            if keys.last().is_none_or(|l| t > l.t) {
                keys.push(k);
            }
        };
        push(s.a.clone(), s.from);
        for m in &s.mid {
            push(m.clone(), m.t);
        }
        if s.to > s.from {
            push(s.b.clone(), s.to);
        }
    }
    // Only the player's view everywhere is no camera at all (renders as before).
    if keys.iter().all(|k| k.preset == Preset::FirstPerson) {
        keys.clear();
    }
    Camera { keys }
}

/// The shortest shot a button puts between keys by hand (seconds).
const FIT_SHORTEST: f64 = 0.3;

/// Puts a shot of `kind` asked for over `from..to` (a button at the playhead), easing `ease`
/// seconds from and to what is around it, without taking out a key by hand: it moves and
/// shortens into the room between the keys around `from`, its eases too if that is tight.
/// Returns where it went, or None (nothing changed) when there is no room between them.
pub(crate) fn insert(
    shots: &mut Vec<Shot>,
    kind: Kind,
    from: f64,
    to: f64,
    ease: f64,
    run: f64,
    around: Kind,
) -> Option<(f64, f64)> {
    let (from, to) = (from.clamp(0.0, run), to.clamp(0.0, run));
    let keys: Vec<f64> = shots.iter().filter(|s| s.kind() == Kind::Free).flat_map(free::times).collect();
    let before = keys.iter().copied().filter(|&t| t <= from).fold(f64::NEG_INFINITY, f64::max) + GAP;
    let after = keys.iter().copied().filter(|&t| t > from).fold(f64::INFINITY, f64::min) - GAP;
    if after - before < FIT_SHORTEST + 2.0 * GAP {
        return None;
    }
    let ease = ease.min((after - before - FIT_SHORTEST) / 2.0);
    let from = from.max(before + ease).min(after - ease - FIT_SHORTEST);
    let to = to.max(from + FIT_SHORTEST).min(after - ease);
    insert_exact(shots, kind, from, to, ease, run, around);
    Some((from, to))
}

/// Puts a shot of `kind` over exactly `from..to`, easing `ease` seconds from and to what is
/// around it: shots under it are cut back or split (keys by hand there go). With nothing around,
/// `around` is (the player's view, or where there is none, a chase).
pub(crate) fn insert_exact(shots: &mut Vec<Shot>, kind: Kind, from: f64, to: f64, ease: f64, run: f64, around: Kind) {
    let (from, to) = (from.clamp(0.0, run), to.clamp(0.0, run));
    let (lo, hi) = (from - ease, to + ease);
    if shots.is_empty() {
        if lo > 0.0 {
            shots.push(plain(around, 0.0, lo));
        }
        if hi < run {
            shots.push(plain(around, hi, run));
        }
    }
    let mut out = vec![];
    for s in shots.drain(..) {
        if s.to < lo || s.from > hi {
            out.push(s);
            continue;
        }
        // Cut back or split; a shot by hand keeps the keys on its side: before, holding its last key
        // there; after, only with keys of its own (else it would show a key from before the new shot).
        if s.from < lo {
            let mut left = Shot { to: lo, mid: s.mid.iter().filter(|m| m.t < lo).cloned().collect(), ..s.clone() };
            if s.kind() == Kind::Free {
                left.b = CameraKey { t: lo, ..free::last_key(&left).clone() };
            }
            out.push(left);
        }
        if s.to > hi {
            let mid: Vec<CameraKey> = s.mid.iter().filter(|m| m.t > hi).cloned().collect();
            // Its first key after: one between, else its end when that is a key of its own.
            let first = mid.first().cloned().or_else(|| (!free::held(&s)).then(|| s.b.clone()));
            match first {
                _ if s.kind() != Kind::Free => out.push(Shot { from: hi, mid, ..s }),
                Some(first) => out.push(Shot { from: hi, a: CameraKey { t: hi, ..first }, mid, ..s }),
                None => {}
            }
        }
    }
    out.push(plain(kind, from, to));
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    *shots = out;
}

fn plain(kind: Kind, from: f64, to: f64) -> Shot {
    Shot { from, to, a: kind.key(from), b: kind.key(to), mid: vec![] }
}

/// Moves shot `i` by `by` seconds, or one edge (`edge` -1 its start, 1 its end), kept clear of its neighbours.
pub(crate) fn drag(shots: &mut [Shot], i: usize, edge: i32, by: f64, run: f64) {
    let lo = if i > 0 { shots[i - 1].to + GAP } else { 0.0 };
    let hi = if i + 1 < shots.len() { shots[i + 1].from - GAP } else { run };
    let s = &mut shots[i];
    match edge {
        -1 => s.from = (s.from + by).clamp(lo, s.to),
        1 => s.to = (s.to + by).clamp(s.from, hi),
        _ => {
            let by = by.clamp(lo - s.from, hi - s.to);
            s.from += by;
            s.to += by;
            for m in &mut s.mid {
                m.t += by;
            }
        }
    }
    // An edge pulled in past a key by hand takes it away.
    let (from, to) = (s.from, s.to);
    s.mid.retain(|m| m.t > from && m.t < to);
}

/// Takes shot `i` away, leaving no hole: the same shot either side of it joins up (the player's view
/// round a moment), else the shot before runs on over its time (a shot by hand holding its last key),
/// else the one after starts where it did.
pub(crate) fn remove(shots: &mut Vec<Shot>, i: usize) {
    let gone = shots.remove(i);
    let same = |x: &CameraKey, y: &CameraKey| CameraKey { t: 0.0, ..x.clone() } == CameraKey { t: 0.0, ..y.clone() };
    if i > 0 && i < shots.len() && same(&shots[i - 1].b, &shots[i].a) {
        shots[i - 1].to = shots[i].to;
        shots[i - 1].b = shots[i].b.clone();
        shots.remove(i);
    } else if i > 0 {
        let s = &mut shots[i - 1];
        if s.kind() == Kind::Free && !free::held(s) {
            s.mid.push(s.b.clone());
        }
        s.to = gone.to;
        s.b.t = gone.to;
    } else if let Some(s) = shots.first_mut() {
        s.from = gone.from;
        s.a.t = gone.from;
    }
}

/// One click: an orbit round the player at `at` in slow motion, from and back to what was there
/// (fitted between keys by hand as `insert`); where it went (in the shots' time, `len` long), or None.
/// `to_run`: the run's moment at a time of the shots' (the sections are in the run's, `run` long).
pub(crate) fn slow_orbit(
    shots: &mut Vec<Shot>,
    list: &mut Vec<Section>,
    at: f64,
    (len, run): (f64, f64),
    around: Kind,
    to_run: &dyn Fn(f64) -> f64,
) -> Option<(f64, f64)> {
    let (from, to) = insert(shots, Kind::Orbit, at, at + 2.0, 0.7, len, around)?;
    let inset = ((to - from) * 0.1).min(0.2);
    add_section(list, to_run(from + inset), to_run(to - inset), 0.3, 0.5, run);
    Some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shots_and_keys_both_ways() {
        let c = Camera::from_json(&json!([
            {"t": 0, "preset": "chase"}, {"t": 3, "preset": "chase"},
            {"t": 4, "preset": "orbit", "distance": 200}, {"t": 6.5, "preset": "orbit", "distance": 280},
            {"t": 8.5, "preset": "chase", "angle": 90}
        ]))
        .unwrap();
        let s = shots(&c);
        assert_eq!(s.len(), 3);
        assert_eq!((s[1].from, s[1].to, s[1].a.distance, s[1].b.distance), (4.0, 6.5, 200.0, 280.0));
        assert_eq!((s[2].kind(), s[2].from, s[2].to), (Kind::Side, 8.5, 8.5));
        assert_eq!(camera(&s), c);
    }

    #[test]
    fn a_shot_put_into_nothing_has_the_players_view_round_it() {
        let mut s = vec![];
        insert(&mut s, Kind::Orbit, 4.0, 6.0, 0.7, 12.0, Kind::Player);
        let kinds: Vec<_> = s.iter().map(|s| (s.kind(), s.from, s.to)).collect();
        assert_eq!(kinds, [(Kind::Player, 0.0, 3.3), (Kind::Orbit, 4.0, 6.0), (Kind::Player, 6.7, 12.0)]);
        let keys = camera(&s).to_json();
        assert_eq!(keys[1]["preset"], "first_person");
        assert_eq!(keys[2], json!({"t": 4.0, "preset": "orbit"}));
        // Another into the middle of the player's view splits it; taking it away joins it up again.
        insert(&mut s, Kind::Chase, 9.0, 10.0, 0.5, 12.0, Kind::Player);
        assert_eq!(s.len(), 5);
        remove(&mut s, 3);
        assert_eq!(s.len(), 3);
        assert_eq!((s[2].from, s[2].to), (6.7, 12.0));
        // Only the player's view: no keys at all.
        remove(&mut s, 1);
        assert!(camera(&s).keys.is_empty());
    }

    #[test]
    fn a_shot_into_a_held_one_by_hand_and_out_again_leaves_it_as_it_was() {
        let free = |t: f64, yaw: f64| CameraKey {
            yaw,
            hold: srl_runner::camera::Hold::Tripod,
            ..CameraKey::new(t, srl_runner::camera::Preset::Free)
        };
        let mut s = vec![];
        free::set_key(&mut s, free(2.0, 10.0), 12.0, Kind::Player);
        free::set_key(&mut s, free(3.0, 20.0), 12.0, Kind::Player);
        let before = s.clone();
        // The player's view in its hold: cut back holding the last key, nothing after it.
        insert(&mut s, Kind::Player, 6.0, 8.0, 0.7, 12.0, Kind::Player);
        let kinds: Vec<_> = s.iter().map(|x| (x.kind(), x.from, x.to)).collect();
        assert_eq!(kinds, [(Kind::Player, 0.0, 1.3), (Kind::Free, 2.0, 5.3), (Kind::Player, 6.0, 8.0)]);
        assert_eq!((s[1].b.yaw, s[1].b.t), (20.0, 5.3));
        // Taken away: no hole, the shot by hand holds on to where it ended.
        remove(&mut s, 2);
        assert_eq!((s.len(), s[1].to, s[1].b.yaw), (2, 8.0, 20.0));
        // Into the middle of its keys: the part after starts on its own next key.
        let mut s = before;
        free::set_key(&mut s, free(9.0, 30.0), 12.0, Kind::Player);
        insert(&mut s, Kind::Chase, 5.0, 6.0, 0.7, 12.0, Kind::Player);
        let after = s.iter().find(|x| x.kind() == Kind::Free && x.from > 6.0).unwrap();
        assert_eq!((after.from, after.a.yaw), (6.7, 30.0));
    }

    #[test]
    fn a_shot_button_never_takes_out_a_key_by_hand() {
        let free = |t: f64, yaw: f64| CameraKey {
            yaw,
            hold: srl_runner::camera::Hold::Tripod,
            ..CameraKey::new(t, srl_runner::camera::Preset::Free)
        };
        let keys =
            |s: &[Shot]| -> Vec<f64> { s.iter().filter(|x| x.kind() == Kind::Free).flat_map(free::times).collect() };
        // Keys at 2, 3 and 4: the player's view asked for at 2.5 fits between 2 and 3, its eases shortened.
        let mut s = vec![];
        for (t, yaw) in [(2.0, 10.0), (3.0, 20.0), (4.0, 30.0)] {
            free::set_key(&mut s, free(t, yaw), 12.0, Kind::Player);
        }
        let (from, to) = insert(&mut s, Kind::Player, 2.5, 4.5, 0.7, 12.0, Kind::Player).unwrap();
        assert!(from > 2.0 + GAP && to < 3.0 - GAP && to - from >= FIT_SHORTEST - 1e-9);
        // (The part after starts holding key 3, from where the new shot's ease ends.)
        assert!([2.0, 3.0, 4.0].iter().all(|t| keys(&s).contains(t)));
        // No room between keys 0.1 s apart: nothing changes.
        let mut tight = vec![];
        free::set_key(&mut tight, free(2.0, 10.0), 12.0, Kind::Player);
        free::set_key(&mut tight, free(2.1, 20.0), 12.0, Kind::Player);
        let before = tight.clone();
        assert_eq!(insert(&mut tight, Kind::Chase, 2.05, 4.0, 0.7, 12.0, Kind::Player), None);
        assert_eq!(tight, before);
        // A shot by hand whose end is a key of its own keeps it after a shot put into its middle.
        let mut s = shots(&Camera { keys: vec![free(2.0, 10.0), free(9.0, 30.0)] });
        insert(&mut s, Kind::Player, 4.0, 6.0, 0.7, 12.0, Kind::Player).unwrap();
        let last = s.iter().rfind(|x| x.kind() == Kind::Free).unwrap();
        assert_eq!((last.to, last.b.yaw, last.a.yaw), (9.0, 30.0, 30.0));
    }

    #[test]
    fn dragging_keeps_clear_of_neighbours() {
        let mut s = vec![];
        insert(&mut s, Kind::Orbit, 4.0, 6.0, 0.7, 12.0, Kind::Chase);
        drag(&mut s, 1, 0, -10.0, 12.0);
        assert!((s[1].from - (3.3 + GAP)).abs() < 1e-9);
        drag(&mut s, 1, 1, 100.0, 12.0);
        assert!((s[1].to - (6.7 - GAP)).abs() < 1e-9);
    }

    #[test]
    fn one_click_slow_orbit() {
        let (mut s, mut l) = (vec![], vec![]);
        slow_orbit(&mut s, &mut l, 5.0, (12.0, 12.0), Kind::Player, &|t| t);
        assert_eq!(s.len(), 3);
        assert_eq!(l.len(), 1);
        let job = super::super::slow::speed(&l);
        assert!(job.is_on() && job.keys.windows(2).all(|w| w[0].t < w[1].t));
        // Again over it: the old section goes.
        add_section(&mut l, 5.5, 6.0, 0.5, 0.3, 12.0);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].speed, 0.5);
    }
}
