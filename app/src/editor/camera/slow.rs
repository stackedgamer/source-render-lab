// The Camera page's slow motion: sections (a speed held from-to, easing in and out) and freezes (0 %: bullet time), read from and written as the job's speed keys.

use super::shots::GAP;
use srl_runner::camera::speed::{Freeze, SpeedKey, LONGEST_FREEZE, SLOWEST};
use srl_runner::camera::Speed;

/// A stretch of slow (or fast) motion: `speed` from `from` to `to`, easing from and back to normal
/// over `ease_in` before and `ease_out` after. Or a freeze (`freeze` > 0, speed 0): the run held at
/// `from` (= `to`) for `freeze` seconds of video; its camera is the shots there (`lane.rs`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub(crate) from: f64,
    pub(crate) to: f64,
    pub(crate) speed: f64,
    pub(crate) ease_in: f64,
    pub(crate) ease_out: f64,
    pub(crate) freeze: f64,
}

/// A new freeze's length (s).
pub(crate) const FREEZE_LEN: f64 = 2.5;

impl Section {
    pub(crate) fn is_freeze(&self) -> bool {
        self.freeze > 0.0
    }

    fn freeze_at(t: f64, length: f64) -> Section {
        Section { from: t, to: t, speed: 0.0, ease_in: 0.0, ease_out: 0.0, freeze: length }
    }
}

/// Sections from speed keys: each stretch away from normal speed, at its slowest (or fastest).
pub(crate) fn sections(s: &Speed) -> Vec<Section> {
    let k = &s.keys;
    let mut out = vec![];
    let mut i = 0;
    while i < k.len() {
        if k[i].speed == 1.0 {
            i += 1;
            continue;
        }
        let first = i;
        while i + 1 < k.len() && k[i + 1].speed != 1.0 {
            i += 1;
        }
        let run = &k[first..=i];
        let far =
            run.iter().map(|k| k.speed).fold(1.0, |a: f64, b| if (b - 1.0).abs() > (a - 1.0).abs() { b } else { a });
        let ease_in = if first > 0 { k[first].t - k[first - 1].t } else { 0.0 };
        let ease_out = k.get(i + 1).map_or(0.0, |n| n.t - k[i].t);
        out.push(Section { from: k[first].t, to: k[i].t, speed: far, ease_in, ease_out, freeze: 0.0 });
        i += 1;
    }
    out.extend(s.freezes.iter().map(|f| Section::freeze_at(f.t, f.length)));
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// Speed keys from sections (rising: sections never overlap, eases included).
pub(crate) fn speed(sections: &[Section]) -> Speed {
    let mut keys: Vec<SpeedKey> = vec![];
    let freezes = sections
        .iter()
        .filter(|s| s.is_freeze())
        .map(|s| Freeze { t: s.from, length: s.freeze, orbit: None })
        .collect();
    for s in sections.iter().filter(|s| !s.is_freeze()) {
        let mut push = |t: f64, speed: f64| {
            let t = t.max(0.0);
            match keys.last_mut() {
                Some(l) if t <= l.t => l.speed = speed,
                _ => keys.push(SpeedKey { t, speed }),
            }
        };
        if s.ease_in > 0.0 {
            push(s.from - s.ease_in, 1.0);
        }
        push(s.from, s.speed);
        if s.to > s.from {
            push(s.to, s.speed);
        }
        push(s.to + s.ease_out, 1.0);
    }
    Speed { keys, freezes }
}

/// A freeze at `at`; sections in its way are taken away.
pub(crate) fn add_freeze(list: &mut Vec<Section>, at: f64) {
    list.retain(|o| o.to + o.ease_out < at - GAP || o.from - o.ease_in > at + GAP);
    list.push(Section::freeze_at(at, FREEZE_LEN));
    list.sort_by(|a, b| a.from.total_cmp(&b.from));
}

/// Slow motion pulled down to 0 %: a freeze at its start, in its place.
pub(crate) fn to_freeze(s: &mut Section) {
    *s = Section::freeze_at(s.from, FREEZE_LEN);
}

/// A new section `from..to` at `speed`, easing `ease` either side; sections in its way are taken away.
pub(crate) fn add_section(list: &mut Vec<Section>, from: f64, to: f64, speed: f64, ease: f64, run: f64) {
    let ease_in = ease.min(from).max(0.0);
    let s = Section { from, to: to.min(run), speed: speed.max(SLOWEST), ease_in, ease_out: ease, freeze: 0.0 };
    list.retain(|o| o.to + o.ease_out < s.from - s.ease_in || o.from - o.ease_in > s.to + s.ease_out);
    list.push(s);
    list.sort_by(|a, b| a.from.total_cmp(&b.from));
}

/// Moves section `i` by `by` seconds, or one end (-1 its start, 1 its end), clear of its neighbours.
pub(crate) fn drag_section(list: &mut [Section], i: usize, edge: i32, by: f64, run: f64) {
    let lo = if i > 0 { list[i - 1].to + list[i - 1].ease_out + GAP } else { 0.0 };
    let hi = if i + 1 < list.len() { list[i + 1].from - list[i + 1].ease_in - GAP } else { run };
    let s = &mut list[i];
    // A freeze has no ends in the run's time: it moves, and its end (on the timeline, where it takes its
    // length) sets the length.
    if s.is_freeze() && edge == 1 {
        s.freeze = ((s.freeze + by) * 10.0).round().clamp(5.0, LONGEST_FREEZE * 10.0) / 10.0;
        return;
    }
    let edge = if s.is_freeze() { 0 } else { edge };
    match edge {
        -1 => s.from = (s.from + by).clamp(lo + s.ease_in, s.to),
        1 => s.to = (s.to + by).clamp(s.from, hi - s.ease_out),
        _ => {
            let by = by.clamp(lo - (s.from - s.ease_in), hi - (s.to + s.ease_out));
            s.from += by;
            s.to += by;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sections_and_keys_both_ways() {
        let sp = Speed::from_json(&json!([
            {"t": 0, "speed": 1}, {"t": 3.8, "speed": 1}, {"t": 4.4, "speed": 0.3}, {"t": 6.2, "speed": 0.3}, {"t": 7, "speed": 1}
        ]))
        .unwrap();
        let s = sections(&sp);
        assert_eq!(s.len(), 1);
        let x = &s[0];
        assert!((x.from - 4.4).abs() < 1e-9 && (x.to - 6.2).abs() < 1e-9 && x.speed == 0.3);
        assert!((x.ease_in - 0.6).abs() < 1e-9 && (x.ease_out - 0.8).abs() < 1e-9);
        let back = speed(&s);
        assert_eq!(back.keys.len(), 4);
        assert!(back.keys.iter().zip(&sp.keys[1..]).all(|(a, b)| (a.t - b.t).abs() < 1e-9 && a.speed == b.speed));
    }

    #[test]
    fn a_freeze_both_ways_and_from_zero_percent() {
        let mut list = sections(&Speed::from_json(&json!([{"t": 1, "speed": 0.5}, {"t": 2, "speed": 1}])).unwrap());
        add_freeze(&mut list, 4.0);
        let sp = speed(&list);
        assert_eq!((sp.keys.len(), sp.freezes.len()), (2, 1));
        assert_eq!(sections(&sp), list);
        to_freeze(&mut list[0]);
        assert!(list[0].is_freeze() && list[0].from == 1.0);
        // A freeze put on slow motion takes its place.
        let mut one = sections(&Speed::from_json(&json!([{"t": 1, "speed": 0.5}, {"t": 2, "speed": 1}])).unwrap());
        add_freeze(&mut one, 1.5);
        assert_eq!(one.len(), 1);
    }
}
