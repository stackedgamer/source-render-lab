// The named edits: the only way a project changes. Each keeps clips sorted, on the
// project's frames, inside their media and never overlapping, and linked clips together.

mod clipboard;
mod colour;
mod crossfade;
mod link;
mod moving;
mod placement;
mod replace;
pub mod snap;
mod speed;
mod title;
mod tracks;
pub mod undo;

pub use clipboard::{copy, paste, Clipboard};
pub use colour::{set_colour, set_look};
pub(crate) use crossfade::fit_crossfades;
pub use crossfade::set_crossfade;
pub use link::{link, unlink};
use link::{linked_edit, tidy_links};
pub use moving::{move_clip, trim};
pub use placement::{key_times, neighbour_keys, reset_placement, set_setting, set_smooth, toggle_key};
pub use replace::replace_media;
pub use speed::{set_speed, stretch, toggle_speed_key};
use title::drop_unused_titles;
pub use title::{add_title, set_title};
pub use tracks::{add_track, move_to_track, move_track, remove_track};

use crate::project::{Clip, ClipId, MediaId, Project, Track, MAX_VOLUME};
use crate::time::Time;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Start,
    End,
}

/// The first frame start at or after `t`.
fn ceil(p: &Project, t: Time) -> Time {
    let a = p.rate.at(p.rate.index(t));
    if a < t {
        p.rate.at(p.rate.index(t) + 1)
    } else {
        a
    }
}

/// The last frame start at or before `t`.
fn floor(p: &Project, t: Time) -> Time {
    p.rate.at(p.rate.index(t))
}

/// Puts a clip at its `at`. Where that's free it goes there; where it would
/// cover other clips it goes in at the nearest of their edges instead, and the
/// clips from there on move later by its length.
pub(super) fn place(track: &mut Track, mut clip: Clip) {
    let hit = |c: &Clip| c.at < clip.end() && clip.at < c.end();
    let point =
        track.clips.iter().filter(|c| hit(c)).flat_map(|c| [c.at, c.end()]).min_by_key(|&e| ((e - clip.at).0.abs(), e));
    if let Some(at) = point {
        clip.at = at;
        for c in track.clips.iter_mut().filter(|c| c.at >= at) {
            c.at = c.at + clip.len;
        }
    }
    let k = track.clips.partition_point(|c| c.at < clip.at);
    // A crossfade belongs to the two clips it joins: the one now after this clip loses its.
    if let Some(next) = track.clips.get_mut(k) {
        next.crossfade = Time::ZERO;
    }
    clip.crossfade = Time::ZERO;
    track.clips.insert(k, clip);
}

/// Keeps a clip's fades inside it after its length changed.
pub(super) fn fit_fades(c: &mut Clip) {
    c.fade_in = c.fade_in.min(c.len);
    c.fade_out = c.fade_out.min(c.len - c.fade_in);
}

/// Adds the whole media file at `at` (None: after the last clip of its track):
/// a title on the titles track, a sound-only file on a sound track without
/// videos' sound, a video file's picture on the first video track and its
/// sound, linked, on the first sound track free there. Returns the picture
/// (or the one clip).
pub fn add(p: &mut Project, media: MediaId, at: Option<Time>) -> Option<ClipId> {
    let m = p.media(media)?;
    let (duration, sound) = (m.duration, m.video && m.audio);
    let len = floor(p, duration);
    if len <= Time::ZERO {
        return None;
    }
    let track = p.track_for(media);
    let at = match at {
        Some(t) => p.rate.snap(t).max(Time::ZERO),
        None => p.tracks[track].clips.last().map(|c| c.end()).unwrap_or(Time::ZERO),
    };
    let id = ClipId(p.fresh_id());
    if !linked_edit(p, |p| {
        place(&mut p.tracks[track], Clip::new(id, media, Time::ZERO, len, at));
        true
    }) {
        return None;
    }
    if sound {
        let pic = p.clip(id)?.clone();
        let t = p.free_sound_track(pic.at, pic.end());
        let g = p.fresh_id();
        let snd = Clip { id: ClipId(p.fresh_id()), link: Some(g), ..pic };
        p.clip_mut(id)?.link = Some(g);
        place(&mut p.tracks[t], snd);
    }
    Some(id)
}

/// Cuts every clip under `at` in two. Returns the new right-hand parts.
pub fn split(p: &mut Project, at: Time) -> Vec<ClipId> {
    let at = p.rate.snap(at);
    let mut made = vec![];
    // The right parts of linked clips: (part, the left part's link).
    let mut linked = vec![];
    for t in 0..p.tracks.len() {
        let Some(k) = p.tracks[t].clips.iter().position(|c| c.at < at && at < c.end()) else { continue };
        let id = ClipId(p.fresh_id());
        // A title's two parts each get their own text, so editing one leaves the other.
        let media = p.tracks[t].clips[k].media;
        let copy = p.media(media).filter(|m| m.title.is_some()).cloned();
        let media = copy.map_or(media, |m| p.add_media(m));
        let c = &mut p.tracks[t].clips[k];
        linked.extend(c.link.map(|g| (id, g)));
        let left = at - c.at;
        let mut right = Clip {
            id,
            media,
            from: c.source(at),
            len: c.len - left,
            at,
            fade_in: Time::ZERO,
            crossfade: Time::ZERO,
            link: None,
            ..c.clone()
        };
        c.len = left;
        c.fade_out = Time::ZERO;
        fit_fades(c);
        fit_fades(&mut right);
        p.tracks[t].clips.insert(k + 1, right);
        made.push(id);
    }
    // Linked to each other under a new number (a part alone isn't linked).
    let mut fresh = std::collections::HashMap::new();
    for (id, g) in linked {
        let g = *fresh.entry(g).or_insert_with(|| p.fresh_id());
        if let Some(c) = p.clip_mut(id) {
            c.link = Some(g);
        }
    }
    tidy_links(p);
    fit_crossfades(p);
    made
}

/// The part of the timeline to export, on frames, either way round; one shorter
/// than a frame (or None) is all of it.
pub fn set_range(p: &mut Project, range: Option<(Time, Time)>) -> bool {
    let old = p.range;
    p.range = range.and_then(|(a, b)| {
        let (a, b) = (p.rate.snap(a.min(b)).max(Time::ZERO), p.rate.snap(a.max(b)));
        (b > a).then_some((a, b))
    });
    p.range != old
}

/// A clip's sound volume in percent (0 to 400).
pub fn set_volume(p: &mut Project, id: ClipId, percent: u16) -> bool {
    let Some((t, k)) = p.find(id) else { return false };
    let c = &mut p.tracks[t].clips[k];
    let old = c.volume;
    c.volume = percent.min(MAX_VOLUME);
    c.volume != old
}

/// A clip's fade in and out lengths (on frames, within the clip; the fade in first). Linked clips lined
/// up with it (same start and end: a video and its own sound) fade with it, so the sound doesn't play
/// on over a picture fading to black.
pub fn set_fades(p: &mut Project, id: ClipId, fade_in: Time, fade_out: Time) -> bool {
    let Some((t, k)) = p.find(id) else { return false };
    let (fade_in, fade_out) = (p.rate.snap(fade_in).max(Time::ZERO), p.rate.snap(fade_out).max(Time::ZERO));
    let (at, end) = (p.tracks[t].clips[k].at, p.tracks[t].clips[k].end());
    let mut changed = false;
    for other in p.group(id) {
        let Some((t, k)) = p.find(other) else { continue };
        let c = &mut p.tracks[t].clips[k];
        if other != id && (c.at != at || c.end() != end) {
            continue;
        }
        let old = c.clone();
        (c.fade_in, c.fade_out) = (fade_in, fade_out);
        fit_fades(c);
        changed |= *c != old;
    }
    changed
}

/// Takes a clip off its track (the one after it loses its crossfade).
fn take(p: &mut Project, id: ClipId) -> Option<(usize, Clip)> {
    let (t, k) = p.find(id)?;
    let c = p.tracks[t].clips.remove(k);
    if let Some(next) = p.tracks[t].clips.get_mut(k) {
        next.crossfade = Time::ZERO;
    }
    Some((t, c))
}

/// Removes a clip and the clips linked to it, and leaves their gaps.
pub fn delete(p: &mut Project, id: ClipId) -> bool {
    let group = p.group(id);
    for &c in &group {
        take(p, c);
    }
    drop_unused_titles(p);
    !group.is_empty()
}

/// Takes a file out of the project: every clip of it (and the clips linked to
/// those) goes, leaving gaps. The file itself stays on disk.
pub fn remove_media(p: &mut Project, media: MediaId) -> bool {
    let clips: Vec<ClipId> =
        p.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.media == media).map(|c| c.id).collect();
    for c in clips {
        delete(p, c);
    }
    let before = p.media.len();
    p.media.retain(|m| m.id != media);
    p.media.len() < before
}

/// Removes a clip and the clips linked to it; on each of their tracks the
/// clips after move earlier by its length (and the clips linked to those along).
pub fn ripple_delete(p: &mut Project, id: ClipId) -> bool {
    let group = p.group(id);
    let done = !group.is_empty()
        && linked_edit(p, |p| {
            for &g in &group {
                let Some((t, c)) = take(p, g) else { continue };
                for n in p.tracks[t].clips.iter_mut().filter(|n| n.at >= c.end()) {
                    n.at = n.at - c.len;
                }
            }
            true
        });
    drop_unused_titles(p);
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::media;

    pub(super) fn s(x: f64) -> Time {
        Time::from_secs(x)
    }

    /// A project with clips of the given lengths, end to end.
    pub(super) fn project(lens: &[f64]) -> (Project, Vec<ClipId>) {
        let mut p = Project::new("t");
        let mut ids = vec![];
        for (i, &l) in lens.iter().enumerate() {
            let m = p.add_media(media(&format!("m{i}"), l));
            ids.push(add(&mut p, m, None).unwrap());
        }
        (p, ids)
    }

    pub(super) fn layout(p: &Project) -> Vec<(u32, f64, f64)> {
        p.tracks[0].clips.iter().map(|c| (c.id.0, c.at.secs(), c.end().secs())).collect()
    }

    #[test]
    fn removing_media_takes_its_clips() {
        let (mut p, ids) = project(&[4.0, 3.0]);
        let m = p.clip(ids[0]).unwrap().media;
        add(&mut p, m, None);
        assert!(remove_media(&mut p, m));
        assert!(p.media(m).is_none());
        assert!(p.tracks.iter().flat_map(|t| &t.clips).all(|c| c.media != m));
        assert_eq!(layout(&p), vec![(ids[1].0, 4.0, 7.0)], "the other clip stays where it was");
        assert!(!remove_media(&mut p, m));
        p.check().unwrap();
    }

    #[test]
    fn add_appends_and_inserts() {
        let (mut p, ids) = project(&[2.0, 3.0]);
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 2.0), (ids[1].0, 2.0, 5.0)]);
        // On top of the second clip, nearer its start: goes in before it.
        let m = p.media[0].id;
        let c = add(&mut p, m, Some(s(2.5))).unwrap();
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 2.0), (c.0, 2.0, 4.0), (ids[1].0, 4.0, 7.0)]);
        // In free space: just there.
        let d = add(&mut p, m, Some(s(10.0))).unwrap();
        assert_eq!(p.clip(d).unwrap().at, s(10.0));
        p.check().unwrap();
    }

    #[test]
    fn split_on_frames() {
        let (mut p, ids) = project(&[4.0]);
        let made = split(&mut p, s(1.004)); // between frames: snaps to 1.0
        assert_eq!(made.len(), 2, "the picture and its sound");
        let (a, b) = (p.clip(ids[0]).unwrap(), p.clip(made[0]).unwrap());
        assert_eq!((a.at, a.len, b.at, b.from, b.len), (s(0.0), s(1.0), s(1.0), s(1.0), s(3.0)));
        // Each half linked to its own half of the sound.
        assert_eq!((p.group(ids[0]).len(), p.group(made[0]), a.link != b.link), (2, made.clone(), true));
        assert!(split(&mut p, s(1.0)).is_empty(), "on an edge nothing is cut");
        p.check().unwrap();
    }

    #[test]
    fn a_video_fades_with_its_lined_up_sound() {
        let (mut p, ids) = project(&[4.0]);
        let sound = *p.group(ids[0]).iter().find(|c| **c != ids[0]).unwrap();
        set_fades(&mut p, ids[0], s(1.0), s(0.0));
        assert_eq!(p.clip(sound).unwrap().fade_in, s(1.0), "the sound fades in with the picture");
        // Unlinked, the sound keeps its own fades.
        unlink(&mut p, sound);
        set_fades(&mut p, ids[0], s(2.0), s(0.0));
        assert_eq!(p.clip(sound).unwrap().fade_in, s(1.0));
        p.check().unwrap();
    }

    #[test]
    fn fades_stay_inside_through_split_and_trim() {
        let (mut p, ids) = project(&[4.0]);
        set_fades(&mut p, ids[0], s(1.0), s(5.0));
        let c = p.clip(ids[0]).unwrap().clone();
        assert_eq!((c.fade_in, c.fade_out), (s(1.0), s(3.0)), "the fade out fits after the fade in");
        set_fades(&mut p, ids[0], s(1.0), s(1.0));
        set_volume(&mut p, ids[0], 80);
        let right = split(&mut p, s(0.5))[0];
        let (a, b) = (p.clip(ids[0]).unwrap().clone(), p.clip(right).unwrap().clone());
        assert_eq!((a.fade_in, a.fade_out, a.volume), (s(0.5), s(0.0), 80));
        assert_eq!((b.fade_in, b.fade_out, b.volume), (s(0.0), s(1.0), 80));
        trim(&mut p, right, Edge::End, s(1.0));
        assert_eq!(p.clip(right).unwrap().fade_out, s(0.5));
        assert!(!set_volume(&mut p, right, 80));
        set_volume(&mut p, right, 1000);
        assert_eq!(p.clip(right).unwrap().volume, MAX_VOLUME);
        p.check().unwrap();
    }

    #[test]
    fn music_has_its_own_track() {
        let (mut p, _) = project(&[2.0]);
        let m = p.add_media(crate::project::tests::music("song", 30.0));
        let c = add(&mut p, m, None).unwrap();
        assert_eq!(p.find(c), Some((2, 0)), "under the video's sound");
        assert_eq!(p.clip(c).unwrap().at, s(0.0), "after the last clip on its own track");
        assert_eq!(p.group(c), vec![c], "music isn't linked to anything");
        assert_eq!(p.duration(), s(30.0));
        p.check().unwrap();
    }

    #[test]
    fn delete_and_ripple() {
        let (mut p, ids) = project(&[1.0, 2.0, 3.0]);
        let mut q = p.clone();
        delete(&mut p, ids[1]);
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 1.0), (ids[2].0, 3.0, 6.0)]);
        ripple_delete(&mut q, ids[1]);
        assert_eq!(layout(&q), vec![(ids[0].0, 0.0, 1.0), (ids[2].0, 1.0, 4.0)]);
    }

    #[test]
    fn other_media_rates_stay_on_project_frames() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 3.0));
        let mut m = media("b", 2.51);
        m.rate = crate::time::Rate::new(30000, 1001);
        let b = p.add_media(m);
        add(&mut p, a, None);
        let c = add(&mut p, b, None).unwrap();
        let c = p.clip(c).unwrap().clone();
        assert_eq!(p.rate.index(c.len) as f64, (2.51f64 * 60.0).floor());
        p.check().unwrap();
    }
}
