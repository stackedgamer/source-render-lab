// Snapping: a dragged edge or clip jumps to a nearby edit point (clip edges, the
// playhead, the start) when it comes within the tolerance the timeline's zoom gives.

use crate::project::{ClipId, Project};
use crate::time::Time;

/// The points to snap to: every clip's start and end but those of `except`
/// and the clips linked to it (they move with it), the playhead and 0.
pub fn points(p: &Project, except: Option<ClipId>, playhead: Time) -> Vec<Time> {
    let moving = except.map(|id| p.group(id)).unwrap_or_default();
    let mut v: Vec<Time> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter(|c| !moving.contains(&c.id))
        .flat_map(|c| [c.at, c.end()])
        .chain([playhead, Time::ZERO])
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The nearest point within `tol` of `t`.
pub fn nearest(t: Time, points: &[Time], tol: Time) -> Option<Time> {
    points.iter().copied().filter(|&q| (q - t).0.abs() <= tol.0).min_by_key(|&q| (q - t).0.abs())
}

/// Where a clip dragged to start at `to` lands: its start or its end on the
/// nearest point, whichever is closer.
pub fn clip_start(p: &Project, id: ClipId, to: Time, playhead: Time, tol: Time) -> Time {
    let Some(c) = p.clip(id) else { return to };
    let pts = points(p, Some(id), playhead);
    let by_start = nearest(to, &pts, tol).map(|q| q - to);
    let by_end = nearest(to + c.len, &pts, tol).map(|q| q - (to + c.len));
    match (by_start, by_end) {
        (Some(a), Some(b)) => to + if a.0.abs() <= b.0.abs() { a } else { b },
        (Some(d), None) | (None, Some(d)) => to + d,
        (None, None) => to,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::add;
    use crate::project::tests::media;

    #[test]
    fn snaps_start_or_end() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 2.0));
        let b = p.add_media(media("b", 3.0));
        add(&mut p, a, None);
        let c = add(&mut p, b, Some(Time::from_secs(10.0))).unwrap();
        let tol = Time::from_secs(0.2);
        let ph = Time::from_secs(7.0);
        // Its start near the first clip's end (2.0).
        assert_eq!(clip_start(&p, c, Time::from_secs(2.15), ph, tol), Time::from_secs(2.0));
        // Its end (start + 3) near the playhead at 7.0.
        assert_eq!(clip_start(&p, c, Time::from_secs(4.1), ph, tol), Time::from_secs(4.0));
        // Nothing near.
        assert_eq!(clip_start(&p, c, Time::from_secs(5.0), ph, tol), Time::from_secs(5.0));
        assert_eq!(nearest(Time::from_secs(0.1), &points(&p, None, ph), tol), Some(Time::ZERO));
    }
}
