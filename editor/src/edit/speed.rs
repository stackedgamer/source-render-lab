// Speed edits: a percent (or the key there), keys that ramp it, and Ctrl+dragging
// an edge. A clip keeps the part of its file it shows and one of its ends; its
// length follows, growing up to its neighbour at most (the rest of the file is
// then cut off, as a trim would). Nothing else moves. Linked clips change together.

use super::placement::{frame_span, set_keyed, toggle_keyed};
use super::{crossfade::fit_crossfades, fit_fades, floor, Edge};
use crate::project::{speed_value, Clip, ClipId, Keyed, Project, SPEED_RANGE};
use crate::time::Time;

/// A clip whose speed can change: a file's picture or sound (not a title).
fn speedable(p: &Project, id: ClipId) -> bool {
    p.clip(id).and_then(|c| p.media(c.media)).is_some_and(|m| m.title.is_none())
}

/// Sets a clip's speed (percent) at timeline time `t`: its value while it has
/// no keys, else the key there (added if there is none).
pub fn set_speed(p: &mut Project, id: ClipId, t: Time, percent: f64) -> bool {
    let v = speed_value(percent);
    respeed(p, id, Edge::Start, |p, c| {
        let mut k = c.speed.clone();
        set_keyed(&mut k, frame_span(p, c, t), v);
        k
    })
}

/// Adds a speed key at timeline time `t` with the speed there, or takes away
/// the one there (the last one leaves its speed).
pub fn toggle_speed_key(p: &mut Project, id: ClipId, t: Time) -> bool {
    respeed(p, id, Edge::Start, |p, c| {
        let mut k = c.speed.clone();
        toggle_keyed(&mut k, frame_span(p, c, t), false);
        k
    })
}

/// Ctrl+dragging an edge to `to`: the same part of the file fills the clip from
/// its other end to there, the whole speed (every key) scaled to fit.
pub fn stretch(p: &mut Project, id: ClipId, edge: Edge, to: Time) -> bool {
    let Some(c) = p.clip(id).cloned() else { return false };
    let frame = p.rate.frame();
    let to = p.rate.snap(to);
    let len = match edge {
        Edge::End => to - c.at,
        Edge::Start => c.end() - to,
    }
    .max(frame);
    // Held so every value stays in range.
    let values: Vec<f64> = std::iter::once(c.speed.value).chain(c.speed.keys.iter().map(|k| k.1)).collect();
    let (lo, hi) = SPEED_RANGE;
    let (min, max) = values.iter().fold((f64::MAX, 0.0f64), |(a, b), &v| (a.min(v), b.max(v)));
    let f = (c.len.0 as f64 / len.0 as f64).clamp(lo / min, hi / max);
    let keep = if edge == Edge::End { Edge::Start } else { Edge::End };
    // Rounded down (a hair slower): the file then fills at least the length
    // dragged to, so the clip ends exactly there (to 2/3 it would otherwise
    // fall a hair short of a frame and land a frame off).
    let down = |v: f64| speed_value((v * 100.0).floor() / 100.0);
    respeed(p, id, keep, |_, c| {
        let k = c.speed.scaled(f);
        Keyed { value: down(k.value), keys: k.keys.into_iter().map(|(t, v)| (t, down(v))).collect() }
    })
}

/// Gives a clip and each clip linked to it the speed `change` makes, keeping
/// the part of the file each shows and the `keep` end where it is. Clips that
/// lined up before still do (they all stop where the first has to).
fn respeed(p: &mut Project, id: ClipId, keep: Edge, change: impl Fn(&Project, &Clip) -> Keyed) -> bool {
    if !speedable(p, id) {
        return false;
    }
    let before = p.clone();
    let lined_up = |c: &Clip, o: &Clip| (c.at, c.len) == (o.at, o.len);
    let first = before.clip(id).cloned().expect("speedable");
    let group: Vec<ClipId> = before.group(id).into_iter().filter(|&g| speedable(&before, g)).collect();
    let mut made = vec![];
    for &g in &group {
        let (t, k) = before.find(g).expect("in the group");
        let c = &before.tracks[t].clips[k];
        let speed = change(&before, c);
        made.push((t, k, refit(&before, t, k, Clip { speed, ..c.clone() }, c.source_end(), keep)));
    }
    // The ones lined up with the clip go to the shortest of them.
    let shortest =
        made.iter().filter(|(t, k, _)| lined_up(&before.tracks[*t].clips[*k], &first)).map(|m| m.2.len).min();
    for (t, k, mut c) in made {
        if let Some(len) = shortest.filter(|_| lined_up(&before.tracks[t].clips[k], &first)) {
            c = cut_to(c, len, keep);
        }
        fit_fades(&mut c);
        p.tracks[t].clips[k] = c;
    }
    fit_crossfades(p);
    *p != before
}

/// Clip `k` of track `t` with its new speed `c`: as long as showing the file
/// up to `span_end` takes, the `keep` end held, never over its neighbour or
/// past its file's ends, on frames, at least a frame.
fn refit(p: &Project, t: usize, k: usize, c: Clip, span_end: Time, keep: Edge) -> Clip {
    let clips = &p.tracks[t].clips;
    let frame = p.rate.frame();
    let duration = p.media(c.media).map_or(Time::ZERO, |m| m.duration);
    match keep {
        Edge::Start => {
            let next = clips.get(k + 1).map_or(Time(i64::MAX), |n| n.at);
            let file_end = floor(p, c.last_within(duration));
            let end = p.rate.snap(c.timeline(span_end)).min(next).min(file_end).max(c.at + frame);
            Clip { len: end - c.at, ..c }
        }
        Edge::End => {
            let end = c.end();
            let prev = if k > 0 { clips[k - 1].end() } else { Time::ZERO };
            // The clip as if its end showed `span_end`: where its start goes.
            let anchor = Clip { at: end, from: span_end, ..c.clone() };
            let file_start = super::ceil(p, anchor.timeline(Time::ZERO));
            let at = p.rate.snap(anchor.timeline(c.from)).max(prev).max(file_start).min(end - frame);
            Clip { at, from: anchor.source(at), len: end - at, ..c }
        }
    }
}

/// A refitted clip cut down to `len`, at the end that isn't kept.
fn cut_to(c: Clip, len: Time, keep: Edge) -> Clip {
    if len >= c.len {
        return c;
    }
    match keep {
        Edge::Start => Clip { len, ..c },
        Edge::End => {
            let at = c.end() - len;
            Clip { at, from: c.source(at), len, ..c }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{layout, project, s};
    use super::super::*;
    use crate::project::{Keyed, TrackKind};

    #[test]
    fn faster_shortens_slower_grows_to_the_next_clip() {
        let (mut p, ids) = project(&[4.0, 2.0]);
        move_clip(&mut p, ids[1], s(6.0));
        // Twice as fast: the same 4 s of file in 2 s, a gap after it, nothing moves.
        assert!(set_speed(&mut p, ids[0], s(1.0), 200.0));
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 2.0), (ids[1].0, 6.0, 8.0)]);
        let c = p.clip(ids[0]).unwrap().clone();
        assert_eq!(c.source_end(), s(4.0));
        // Its sound too, the same.
        let snd = p.group(ids[0])[1];
        assert_eq!((p.clip(snd).unwrap().len, p.clip(snd).unwrap().speed.value), (s(2.0), 200.0));
        // Half speed: 8 s wanted, 6 s of room: grows to the next clip, the rest cut off.
        assert!(set_speed(&mut p, ids[0], s(1.0), 50.0));
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 6.0), (ids[1].0, 6.0, 8.0)]);
        assert_eq!(p.clip(ids[0]).unwrap().source_end(), s(3.0));
        // Back to 100 %: the 3 s of file it still shows (a trim brings the rest back).
        set_speed(&mut p, ids[0], s(1.0), 100.0);
        assert_eq!(layout(&p)[0], (ids[0].0, 0.0, 3.0));
        trim(&mut p, ids[0], Edge::End, s(5.0));
        assert_eq!(layout(&p)[0], (ids[0].0, 0.0, 4.0), "up to the file's end");
        assert!(!set_speed(&mut p, ids[0], s(0.0), 100.0), "no change");
        p.check().unwrap();
    }

    #[test]
    fn trims_and_splits_on_the_files_time() {
        let (mut p, ids) = project(&[10.0]);
        set_speed(&mut p, ids[0], s(0.0), 200.0);
        // 5 s long now; trimming the start a second in starts 2 s into the file.
        trim(&mut p, ids[0], Edge::Start, s(1.0));
        let c = p.clip(ids[0]).unwrap().clone();
        assert_eq!((c.at, c.from, c.len), (s(1.0), s(2.0), s(4.0)));
        // Trimmed back past the file's start: stops where the file starts.
        trim(&mut p, ids[0], Edge::Start, s(-3.0));
        assert_eq!((p.clip(ids[0]).unwrap().at, p.clip(ids[0]).unwrap().from), (s(0.0), s(0.0)));
        // The end stops at the file's end: 10 s of file at 200 % is 5 s.
        trim(&mut p, ids[0], Edge::End, s(9.0));
        assert_eq!(p.clip(ids[0]).unwrap().end(), s(5.0));
        // A split's right part starts where the file was.
        let right = split(&mut p, s(2.0))[0];
        assert_eq!(p.clip(right).unwrap().from, s(4.0));
        p.check().unwrap();
    }

    #[test]
    fn ctrl_drag_stretches() {
        let (mut p, ids) = project(&[4.0, 2.0]);
        move_clip(&mut p, ids[1], s(10.0));
        // The end dragged from 4 s to 8 s: the 4 s of file at 50 %.
        assert!(stretch(&mut p, ids[0], Edge::End, s(8.0)));
        let c = p.clip(ids[0]).unwrap().clone();
        assert_eq!((c.at, c.len, c.speed.value, c.source_end()), (s(0.0), s(8.0), 50.0, s(4.0)));
        // Past the next clip: stops there, the rest of the file cut off.
        stretch(&mut p, ids[0], Edge::End, s(12.0));
        assert_eq!(p.clip(ids[0]).unwrap().end(), s(10.0));
        // To two thirds (8 s of file in 12 s): exactly where dropped, the file from its start.
        let (mut q, ids2) = project(&[8.0, 8.0]);
        trim(&mut q, ids2[0], Edge::End, s(4.0));
        stretch(&mut q, ids2[1], Edge::Start, s(4.0));
        let c = q.clip(ids2[1]).unwrap().clone();
        assert_eq!((c.at, c.end(), c.speed.value), (s(4.0), s(16.0), 66.66));
        assert!(c.from < s(0.001) && c.source_end() <= s(8.0));
        q.check().unwrap();
        // The start dragged later: the end stays, faster.
        let (mut p, ids) = project(&[4.0]);
        stretch(&mut p, ids[0], Edge::Start, s(2.0));
        let c = p.clip(ids[0]).unwrap().clone();
        assert_eq!((c.at, c.end(), c.from, c.speed.value), (s(2.0), s(4.0), s(0.0), 200.0));
        // Never past the fastest speed: 4 s of file in no less than 0.4 s.
        stretch(&mut p, ids[0], Edge::Start, s(3.99));
        assert_eq!(p.clip(ids[0]).unwrap().speed.value, 1000.0);
        assert_eq!(p.clip(ids[0]).unwrap().len, s(0.4));
        p.check().unwrap();
    }

    #[test]
    fn ramps_with_keys_and_music_alone() {
        let (mut p, ids) = project(&[4.0]);
        // A key at 1 s (100 %), one at 2 s set to 50 %: slowing from 1 s of file to 2 s.
        toggle_speed_key(&mut p, ids[0], s(1.0));
        set_speed(&mut p, ids[0], s(2.0), 50.0);
        let c = p.clip(ids[0]).unwrap().clone();
        assert_eq!(c.speed.keys, vec![(s(1.0), 100.0), (s(2.0), 50.0)]);
        // 1 s plain, 1 s of file ramping to half (2 ln 2 = 1.386 s), 2 s at half (4 s): 6.39 s.
        assert_eq!(c.len, p.rate.snap(s(1.0 + 2.0 * 2f64.ln() + 4.0)));
        assert_eq!(key_times(&p, &c), vec![s(1.0), p.rate.snap(s(1.0 + 2.0 * 2f64.ln()))]);
        assert_eq!(p.clip(p.group(ids[0])[1]).unwrap().speed, c.speed, "its sound ramps the same");
        p.check().unwrap();
        // Taking both keys away leaves 50 % (the one left holds it everywhere, so it moves).
        toggle_speed_key(&mut p, ids[0], s(1.0));
        let t2 = key_times(&p, p.clip(ids[0]).unwrap())[0];
        toggle_speed_key(&mut p, ids[0], t2);
        assert_eq!(p.clip(ids[0]).unwrap().speed, Keyed::fixed(50.0));
        // Music on its own sound track, sped up alone.
        let m = p.add_media(crate::project::tests::music("song", 30.0));
        let song = add(&mut p, m, None).unwrap();
        assert_eq!(p.tracks[p.find(song).unwrap().0].kind, TrackKind::Audio);
        set_speed(&mut p, song, s(0.0), 150.0);
        assert_eq!(p.clip(song).unwrap().len, s(20.0));
        // Titles have no speed.
        let t = add_title(&mut p, crate::project::Title::new("x"), s(0.0), s(2.0)).unwrap();
        assert!(!set_speed(&mut p, t, s(0.0), 200.0));
        p.check().unwrap();
    }
}
