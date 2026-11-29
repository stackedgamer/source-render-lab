// Whom the camera follows at each moment of a race (docs/race-follow.md): whose place, and whose own view the game shows.

use super::path::{place, Key, EVERY};
use super::speed::{ease, Timeline};
use super::{Camera, CameraKey, Preset};

/// Whom the camera follows at a moment: runner `a`'s place mixed toward runner `b`'s by `m`, and whose own
/// view (the game's observer target) it shows, if any of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Whom {
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) m: f64,
    pub(crate) own: Option<usize>,
}

impl Whom {
    fn one(k: &CameraKey) -> Whom {
        let own = (k.preset == Preset::FirstPerson).then_some(k.runner());
        Whom { a: k.runner(), b: k.runner(), m: 0.0, own }
    }

    /// The runner seen as followed: solid, with the overlays.
    pub(crate) fn main(&self) -> usize {
        if self.m < 0.5 {
            self.a
        } else {
            self.b
        }
    }
}

/// Whom the camera follows at `video`: between keys on different runners from one to the other as the
/// camera eases (a cut: at once); the own view of the runner whose `first_person` key it eases into or
/// out of; between two such keys of different runners each to the middle (eyes don't glide).
pub(super) fn whom(keys: &[Key], video: f64) -> Whom {
    let i = keys.partition_point(|k| k.video <= video);
    if i == 0 || i == keys.len() {
        return Whom::one(keys[i.saturating_sub(1)].key);
    }
    let (a, b) = (&keys[i - 1], &keys[i]);
    let (ka, kb) = (a.key, b.key);
    let s = (video - a.video) / (b.video - a.video);
    let m = if ka.runner() == kb.runner() { 0.0 } else { ease(s) };
    let own = match (ka.preset == Preset::FirstPerson, kb.preset == Preset::FirstPerson) {
        (true, true) => Some(if s < 0.5 { ka.runner() } else { kb.runner() }),
        (true, false) => Some(ka.runner()),
        (false, true) => Some(kb.runner()),
        (false, false) => None,
    };
    Whom { a: ka.runner(), b: kb.runner(), m, own }
}

/// Whom the camera follows at the video's time `video` (the race's first runner without keys).
pub(crate) fn whom_at(camera: &Camera, timeline: &Timeline, video: f64) -> Whom {
    if !camera.is_on() {
        return Whom { a: 0, b: 0, m: 0.0, own: None };
    }
    whom(&place(&camera.keys, timeline), video)
}

/// Whose own view the game must show, as changes at the clip's game time: the runner of each
/// `first_person` key, switched to in the middle of the stretch before it that shows none (from the
/// start for the first), so the game's view has settled on them before it is seen. Empty while
/// it is the first runner's throughout.
pub fn observed(camera: &Camera, timeline: &Timeline, video_len: f64) -> Vec<(f64, usize)> {
    if !camera.follows_others() {
        return vec![];
    }
    let keys = place(&camera.keys, timeline);
    let n = ((video_len + 0.1) / EVERY).ceil() as usize;
    let mut times: Vec<f64> = (0..=n).map(|i| i as f64 * EVERY).collect();
    times.extend(keys.iter().map(|k| k.video));
    times.sort_by(f64::total_cmp);
    // Stretches needing one runner's view: (first, last, runner).
    let mut needs: Vec<(f64, f64, usize)> = vec![];
    for v in times {
        let Some(k) = whom(&keys, v).own else { continue };
        match needs.last_mut() {
            Some(l) if l.2 == k => l.1 = v,
            _ => needs.push((v, v, k)),
        }
    }
    let mut out: Vec<(f64, usize)> = vec![];
    let mut seen = 0;
    for (i, &(first, _, k)) in needs.iter().enumerate() {
        if k == seen {
            continue;
        }
        let at = if i == 0 { 0.0 } else { (needs[i - 1].1 + first) / 2.0 };
        out.push((timeline.game_at(at), k));
        seen = k;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Speed;
    use serde_json::json;

    #[test]
    fn whose_own_view_the_game_shows() {
        let tl = Speed::default().timeline(10.0);
        // A chase of the first, easing into the second's view: theirs from the start.
        let cam = Camera::from_json(&json!([
            {"t": 0, "preset": "chase"}, {"t": 1, "preset": "chase"},
            {"t": 2, "preset": "first_person", "follow": 2}, {"t": 3, "preset": "first_person", "follow": 2}
        ]))
        .unwrap();
        assert_eq!(observed(&cam, &tl, 4.0), vec![(0.0, 1)]);
        // The first's view, a chase of the second, the third's view: switched midway between.
        let cam = Camera::from_json(&json!([
            {"t": 0, "preset": "first_person"}, {"t": 1, "preset": "first_person"},
            {"t": 2, "preset": "chase", "follow": 2}, {"t": 3, "preset": "chase", "follow": 2},
            {"t": 4, "preset": "first_person", "follow": 3}, {"t": 5, "preset": "first_person", "follow": 3}
        ]))
        .unwrap();
        let o = observed(&cam, &tl, 6.0);
        assert!(o.len() == 1 && (o[0].0 - 2.5).abs() < 0.01 && o[0].1 == 2, "{o:?}");
        assert_eq!(whom_at(&cam, &tl, 2.6).main(), 1);
        assert_eq!(whom_at(&cam, &tl, 3.6).main(), 2);
    }
}
