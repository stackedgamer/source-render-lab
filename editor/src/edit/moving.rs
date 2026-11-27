// Moving and trimming clips, with the clips linked to them.

use super::{ceil, crossfade::fit_crossfades, fit_fades, floor, link::linked_edit, place, Edge};
use crate::project::{Clip, ClipId, Project};
use crate::time::Time;

/// Moves one edge of a clip to `to`, as far as its media and its neighbours
/// allow; the same edge of each clip linked to it moves as much (all stop
/// where the first one has to).
pub fn trim(p: &mut Project, id: ClipId, edge: Edge, to: Time) -> bool {
    let Some(c) = p.clip(id) else { return false };
    let edge_of = |c: &Clip| if edge == Edge::Start { c.at } else { c.end() };
    let mut by = p.rate.snap(to) - edge_of(c);
    let group = p.group(id);
    for &g in &group {
        let mut q = p.clone();
        let Some(from) = q.clip(g).map(edge_of) else { continue };
        trim_one(&mut q, g, edge, from + by);
        let got = q.clip(g).map_or(Time::ZERO, edge_of) - from;
        if got.0.abs() < by.0.abs() {
            by = got;
        }
    }
    let before = p.clone();
    for &g in &group {
        if let Some(from) = p.clip(g).map(edge_of) {
            trim_one(p, g, edge, from + by);
        }
    }
    *p != before
}

/// Trims one clip alone.
fn trim_one(p: &mut Project, id: ClipId, edge: Edge, to: Time) {
    let Some((t, k)) = p.find(id) else { return };
    let to = p.rate.snap(to);
    let frame = p.rate.frame();
    let c = p.tracks[t].clips[k].clone();
    let Some(m) = p.media(c.media) else { return };
    let clips = &p.tracks[t].clips;
    let mut new = match edge {
        Edge::Start => {
            let before = if k > 0 { clips[k - 1].end() } else { Time::ZERO };
            let lo = before.max(ceil(p, c.timeline(Time::ZERO)));
            let at = to.clamp(lo, c.end() - frame);
            Clip { at, from: c.source(at), len: c.end() - at, ..c.clone() }
        }
        Edge::End => {
            let after = clips.get(k + 1).map(|n| n.at).unwrap_or(Time(i64::MAX));
            let hi = floor(p, after.min(c.last_within(m.duration)));
            let end = to.clamp(c.at + frame, hi.max(c.at + frame));
            Clip { len: end - c.at, ..c.clone() }
        }
    };
    fit_fades(&mut new);
    p.tracks[t].clips[k] = new;
    fit_crossfades(p);
}

/// Moves a clip so it starts at `to`, its linked clips by as much. Into free
/// space it just goes there. Onto other clips it is a reorder: its old place
/// closes up first (the clips after it move earlier), then it goes in at the
/// nearest edge (see `place`). A linked sound that would land on another clip
/// goes to a free sound track; a move that would put a linked picture on
/// another clip doesn't happen.
pub fn move_clip(p: &mut Project, id: ClipId, to: Time) -> bool {
    linked_edit(p, |p| {
        let Some((t, k)) = p.find(id) else { return false };
        let mut c = p.tracks[t].clips.remove(k);
        if let Some(next) = p.tracks[t].clips.get_mut(k) {
            next.crossfade = Time::ZERO;
        }
        let old_end = c.end();
        c.at = p.rate.snap(to).max(Time::ZERO);
        let track = &mut p.tracks[t];
        if track.clips.iter().any(|n| n.at < c.end() && c.at < n.end()) {
            for n in track.clips.iter_mut().filter(|n| n.at >= old_end) {
                n.at = n.at - c.len;
            }
            if c.at >= old_end {
                c.at = c.at - c.len;
            }
        }
        place(track, c);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{layout, project, s};
    use super::super::*;

    #[test]
    fn trim_stops_at_media_and_neighbours() {
        let (mut p, ids) = project(&[4.0, 4.0]);
        // The first clip's end can't pass the second's start, nor its media's end.
        assert!(!trim(&mut p, ids[0], Edge::End, s(6.0)));
        assert!(trim(&mut p, ids[0], Edge::End, s(3.0)));
        assert_eq!(p.clip(ids[0]).unwrap().len, s(3.0));
        // The second's start can come back to 3.0 (its media starts at 0, it's at 4: up to 1 s earlier).
        assert!(trim(&mut p, ids[1], Edge::Start, s(5.0)));
        let c = p.clip(ids[1]).unwrap().clone();
        assert_eq!((c.at, c.from, c.len), (s(5.0), s(1.0), s(3.0)));
        trim(&mut p, ids[1], Edge::Start, s(0.0));
        let c = p.clip(ids[1]).unwrap().clone();
        assert_eq!((c.at, c.from, c.len), (s(4.0), s(0.0), s(4.0)), "media starts at 0");
        // Never shorter than a frame.
        trim(&mut p, ids[1], Edge::End, s(0.0));
        assert_eq!(p.clip(ids[1]).unwrap().len, p.rate.frame());
        p.check().unwrap();
    }

    #[test]
    fn move_into_free_space_or_between() {
        let (mut p, ids) = project(&[2.0, 2.0, 2.0]);
        // Free space: just there, its old place stays empty.
        move_clip(&mut p, ids[0], s(10.0));
        assert_eq!(layout(&p), vec![(ids[1].0, 2.0, 4.0), (ids[2].0, 4.0, 6.0), (ids[0].0, 10.0, 12.0)]);
        // Dropped onto the clip at 2.0, nearer its start: in before it, the rest moves on.
        move_clip(&mut p, ids[0], s(2.2));
        assert_eq!(layout(&p), vec![(ids[0].0, 2.0, 4.0), (ids[1].0, 4.0, 6.0), (ids[2].0, 6.0, 8.0)]);
        // Swapping neighbours: the second dropped on the first's start.
        let (mut p, ids) = project(&[2.0, 3.0]);
        move_clip(&mut p, ids[1], s(0.5));
        assert_eq!(layout(&p), vec![(ids[1].0, 0.0, 3.0), (ids[0].0, 3.0, 5.0)]);
        move_clip(&mut p, ids[1], s(-5.0));
        assert_eq!(p.clip(ids[1]).unwrap().at, s(0.0), "never before the start");
        p.check().unwrap();
    }

    #[test]
    fn reorder_closes_the_old_place() {
        // The middle clip to the front: no gap where it was.
        let (mut p, ids) = project(&[1.0, 2.0, 3.0]);
        move_clip(&mut p, ids[1], s(0.2));
        assert_eq!(layout(&p), vec![(ids[1].0, 0.0, 2.0), (ids[0].0, 2.0, 3.0), (ids[2].0, 3.0, 6.0)]);
        // The first dropped with its start on the last clip's start (3.0 on the
        // timeline as it was): after the middle one, before the last.
        let (mut p, ids) = project(&[1.0, 2.0, 3.0]);
        move_clip(&mut p, ids[0], s(3.1));
        assert_eq!(layout(&p), vec![(ids[1].0, 0.0, 2.0), (ids[0].0, 2.0, 3.0), (ids[2].0, 3.0, 6.0)]);
        // Past the end but overlapping the last: after it.
        let (mut p, ids) = project(&[1.0, 2.0, 3.0]);
        move_clip(&mut p, ids[0], s(5.5));
        assert_eq!(layout(&p), vec![(ids[1].0, 0.0, 2.0), (ids[2].0, 2.0, 5.0), (ids[0].0, 5.0, 6.0)]);
        p.check().unwrap();
    }
}
