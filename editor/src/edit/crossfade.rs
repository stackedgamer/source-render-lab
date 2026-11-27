// Crossfades: setting one (making room where the files end at the cut) and
// keeping every one possible after other edits.

use super::{fit_fades, link::linked_edit};
use crate::project::{ClipId, Project};
use crate::time::Time;

/// The crossfade from the clip before into this one (they must touch), on
/// frames. Where the files have too little past the cut, both clips are
/// shortened at the cut to make room and everything after on the track moves
/// earlier to close up, as dragging one clip over the other would. Each clip
/// linked to it gets the same crossfade where the clip before it touches it
/// (a picture's sound crossfades with the picture); one that can't is cut and
/// moved as the clip is, so they stay together.
pub fn set_crossfade(p: &mut Project, id: ClipId, len: Time) -> bool {
    let joined = |p: &Project, id: ClipId| {
        p.find(id).is_some_and(|(t, k)| k > 0 && p.tracks[t].clips[k - 1].end() == p.tracks[t].clips[k].at)
    };
    if !joined(p, id) {
        return false;
    }
    let group = p.group(id);
    linked_edit(p, |p| {
        let mut changed = false;
        for &g in &group {
            if g == id || joined(p, g) {
                changed |= set_one(p, g, len);
            }
        }
        changed
    })
}

/// One clip's crossfade (making room on its own track).
fn set_one(p: &mut Project, id: ClipId, len: Time) -> bool {
    let Some((t, k)) = p.find(id) else { return false };
    if k == 0 || p.tracks[t].clips[k - 1].end() != p.tracks[t].clips[k].at {
        return false;
    }
    let old = p.tracks[t].clips[k].crossfade;
    let len = p.rate.snap(len).max(Time::ZERO);
    let (lead, tail) = p.halves(len);
    let (a, b) = (p.tracks[t].clips[k - 1].clone(), p.tracks[t].clips[k].clone());
    let after = p.media(a.media).map_or(Time::ZERO, |m| a.room_after(m.duration));
    let frame = p.rate.frame();
    // Never more than leaves each clip a frame; whole frames, so the cut stays on one.
    let ceil = |t: Time| super::ceil(p, t);
    let cut_a = ceil(tail - after).max(Time::ZERO).min(a.len - frame);
    let cut_b = ceil(lead - b.room_before()).max(Time::ZERO).min(b.len - frame);
    let clips = &mut p.tracks[t].clips;
    clips[k - 1].len = a.len - cut_a;
    fit_fades(&mut clips[k - 1]);
    let c = &mut clips[k];
    (c.from, c.len, c.at) = (b.source(b.at + cut_b), b.len - cut_b, b.at - cut_a);
    c.crossfade = len;
    fit_fades(c);
    for n in clips.iter_mut().skip(k + 1) {
        n.at = n.at - (cut_a + cut_b);
    }
    fit_crossfades(p);
    p.tracks[t].clips[k].crossfade != old || cut_a + cut_b > Time::ZERO
}

/// Keeps every crossfade possible after an edit: clips that no longer touch
/// lose theirs; one that no longer has room is shortened to what fits.
pub(crate) fn fit_crossfades(p: &mut Project) {
    let rate = p.rate;
    for t in 0..p.tracks.len() {
        for k in 1..p.tracks[t].clips.len() {
            let (prev, c) = (&p.tracks[t].clips[k - 1], &p.tracks[t].clips[k]);
            if c.crossfade == Time::ZERO {
                continue;
            }
            let fits = if prev.end() != c.at {
                0
            } else {
                let frames = |t: Time| rate.index(t).max(0);
                let after = p.media(prev.media).map_or(Time::ZERO, |m| prev.room_after(m.duration));
                let (_, prev_tail) = p.halves(prev.crossfade);
                // The half before the cut, the half after: whole frames of room.
                let lead = frames(c.room_before()).min(frames(prev.len - prev_tail));
                let tail = frames(after).min(frames(c.len));
                (2 * lead + 1).min(2 * tail)
            };
            let n = rate.index(c.crossfade).min(fits).max(0);
            p.tracks[t].clips[k].crossfade = rate.at(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{layout, project, s};
    use super::super::*;

    #[test]
    fn crossfade_makes_room_or_uses_whats_there() {
        // Whole files: no file past either side of the cut, so both lose half.
        let (mut p, ids) = project(&[4.0, 4.0, 2.0]);
        assert!(set_crossfade(&mut p, ids[1], s(1.0)));
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 3.5), (ids[1].0, 3.5, 7.0), (ids[2].0, 7.0, 9.0)]);
        let b = p.clip(ids[1]).unwrap().clone();
        assert_eq!((b.from, b.crossfade), (s(0.5), s(1.0)));
        p.check().unwrap();
        // Trimmed clips have room: nothing moves.
        let (mut p, ids) = project(&[4.0, 4.0]);
        trim(&mut p, ids[0], Edge::End, s(3.0));
        trim(&mut p, ids[1], Edge::Start, s(5.0));
        move_clip(&mut p, ids[1], s(3.0));
        let before = layout(&p);
        assert!(set_crossfade(&mut p, ids[1], s(1.0)));
        assert_eq!(layout(&p), before);
        // Not touching: no crossfade; the first clip has none.
        assert!(!set_crossfade(&mut p, ids[0], s(1.0)));
        p.check().unwrap();
    }

    #[test]
    fn crossfade_follows_edits() {
        let (mut p, ids) = project(&[4.0, 4.0]);
        set_crossfade(&mut p, ids[1], s(1.0));
        // Trimming the cut apart drops it; undoing that is the history's job.
        let mut q = p.clone();
        trim(&mut q, ids[1], Edge::Start, s(4.0));
        assert_eq!(q.clip(ids[1]).unwrap().crossfade, Time::ZERO);
        // A split inside the clip before keeps it, shortened to what fits.
        let mut q = p.clone();
        split(&mut q, s(3.3));
        let c = q.clip(ids[1]).unwrap();
        assert_eq!(c.crossfade, q.rate.at(25), "the 12 frames before the cut and 13 after");
        q.check().unwrap();
        // Moving or deleting the clip before drops it.
        let mut q = p.clone();
        delete(&mut q, ids[0]);
        assert_eq!(q.clip(ids[1]).unwrap().crossfade, Time::ZERO);
        let mut q = p.clone();
        move_clip(&mut q, ids[1], s(20.0));
        assert_eq!(q.clip(ids[1]).unwrap().crossfade, Time::ZERO);
        q.check().unwrap();
    }
}
