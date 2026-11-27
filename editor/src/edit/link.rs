// Linked clips (a picture and its sound, or any clips tied with Link): an edit
// that moves one brings the others along by as much; Unlink frees them.

use super::{crossfade::fit_crossfades, fit_fades};
use crate::project::{Clip, ClipId, Project, TrackKind};
use crate::time::Time;
use std::collections::{HashMap, HashSet};

/// Ties clips together, each on its own track (with the clips already linked to them).
pub fn link(p: &mut Project, ids: &[ClipId]) -> bool {
    let mut all: Vec<ClipId> = ids.iter().flat_map(|&id| p.group(id)).collect();
    all.sort();
    all.dedup();
    let tracks: HashSet<usize> = all.iter().filter_map(|&id| p.find(id).map(|f| f.0)).collect();
    let first = all.first().and_then(|&id| p.clip(id)).and_then(|c| c.link);
    let one_already = first.is_some() && all.iter().all(|&id| p.clip(id).is_some_and(|c| c.link == first));
    if all.len() < 2 || tracks.len() != all.len() || one_already {
        return false;
    }
    let g = p.fresh_id();
    for id in all {
        if let Some(c) = p.clip_mut(id) {
            c.link = Some(g);
        }
    }
    true
}

/// Frees a clip and every clip linked to it.
pub fn unlink(p: &mut Project, id: ClipId) -> bool {
    let Some(g) = p.clip(id).and_then(|c| c.link) else { return false };
    for c in p.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()).filter(|c| c.link == Some(g)) {
        c.link = None;
    }
    true
}

/// A link left with one clip goes.
pub(super) fn tidy_links(p: &mut Project) {
    let mut count: HashMap<u32, usize> = HashMap::new();
    for g in p.tracks.iter().flat_map(|t| &t.clips).filter_map(|c| c.link) {
        *count.entry(g).or_default() += 1;
    }
    for c in p.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()) {
        if c.link.is_some_and(|g| count[&g] < 2) {
            c.link = None;
        }
    }
}

/// Runs an edit that may move clips, then brings their linked clips along
/// (`bring_along`). If that can't be done the project stays as it was.
pub(super) fn linked_edit(p: &mut Project, f: impl FnOnce(&mut Project) -> bool) -> bool {
    let before = p.clone();
    if !f(p) || !bring_along(&before, p) {
        *p = before;
        return false;
    }
    fit_crossfades(p);
    tidy_links(p);
    *p != before
}

/// How a clip changed: its start on the timeline, in its file, its length.
type Change = (Time, Time, Time);

/// After an edit changed some clips (`before` → `p`), each one linked to them
/// that the edit left alone changes the same way (moved, or shortened at the
/// same end), so pictures and their sound stay together. One that would land
/// on another clip goes, on a sound track, to the first sound track free there
/// (a new one if none); a picture or title can't (false), nor can a clip go
/// past the start or its file's ends, nor clips of one link change differently.
fn bring_along(before: &Project, p: &mut Project) -> bool {
    let old: HashMap<ClipId, Clip> = before.tracks.iter().flat_map(|t| &t.clips).map(|c| (c.id, c.clone())).collect();
    let mut groups: HashMap<u32, (Option<Change>, Vec<ClipId>)> = HashMap::new();
    for c in p.tracks.iter().flat_map(|t| &t.clips) {
        let (Some(g), Some(o)) = (c.link, old.get(&c.id)) else { continue };
        let change = (c.at - o.at, c.from - o.from, c.len - o.len);
        let entry = groups.entry(g).or_default();
        if change == (Time::ZERO, Time::ZERO, Time::ZERO) {
            entry.1.push(c.id);
        } else if entry.0.is_some_and(|x| x != change) {
            return false;
        } else {
            entry.0 = Some(change);
        }
    }
    let followers: Vec<(ClipId, Change)> = groups
        .into_values()
        .filter_map(|(ch, still)| ch.map(|ch| (ch, still)))
        .flat_map(|(ch, still)| still.into_iter().map(move |id| (id, ch)))
        .collect();
    if followers.is_empty() {
        return true;
    }
    let touched: HashSet<usize> = followers.iter().filter_map(|(id, _)| p.find(*id).map(|f| f.0)).collect();
    let mut taken = vec![];
    for (id, (d_at, d_from, d_len)) in followers {
        let Some((t, k)) = p.find(id) else { return false };
        let mut c = p.tracks[t].clips.remove(k);
        (c.at, c.from, c.len) = (c.at + d_at, c.from + d_from, c.len + d_len);
        let inside = p.media(c.media).is_some_and(|m| c.source_end() <= m.duration);
        if c.at < Time::ZERO || c.from < Time::ZERO || c.len < p.rate.frame() || !inside {
            return false;
        }
        fit_fades(&mut c);
        taken.push((t, c));
    }
    taken.sort_by_key(|(_, c)| c.at);
    let mut touched = touched;
    for (t, c) in taken {
        // Free there, and no clip of its own link on it.
        let free = |p: &Project, t: usize| {
            p.tracks[t].clips.iter().all(|n| (n.end() <= c.at || c.end() <= n.at) && n.link != c.link)
        };
        let t = if free(p, t) {
            t
        } else if p.tracks[t].kind == TrackKind::Audio {
            match p.tracks_of(TrackKind::Audio).find(|&k| free(p, k)) {
                Some(k) => k,
                None => p.insert_track(TrackKind::Audio),
            }
        } else {
            return false;
        };
        touched.insert(t);
        let k = p.tracks[t].clips.partition_point(|n| n.at < c.at);
        p.tracks[t].clips.insert(k, c);
    }
    // A crossfade belongs to the two clips it joins: where a clip now follows another one, it goes.
    let prev_of = |p: &Project| -> HashMap<ClipId, ClipId> {
        p.tracks.iter().flat_map(|t| t.clips.windows(2).map(|w| (w[1].id, w[0].id))).collect()
    };
    let (was, now) = (prev_of(before), prev_of(p));
    for t in touched {
        if let Some(track) = p.tracks.get_mut(t) {
            for (k, c) in track.clips.iter_mut().enumerate() {
                if k == 0 || was.get(&c.id) != now.get(&c.id) {
                    c.crossfade = Time::ZERO;
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::tests::{layout, project, s};
    use super::super::*;
    use crate::project::Project;
    use crate::time::Time;

    #[test]
    fn link_and_unlink() {
        let (mut p, ids) = project(&[4.0, 4.0]);
        let sounds: Vec<ClipId> = p.tracks[1].clips.iter().map(|c| c.id).collect();
        assert_eq!(p.group(ids[0]), vec![ids[0], sounds[0]]);
        assert!(unlink(&mut p, sounds[0]));
        assert_eq!((p.group(ids[0]), p.group(sounds[0])), (vec![ids[0]], vec![sounds[0]]));
        assert!(!link(&mut p, &[ids[0], ids[1]]), "two clips on one track can't be linked");
        assert!(link(&mut p, &[ids[0], sounds[0]]));
        assert!(!link(&mut p, &[sounds[0], ids[0]]), "already linked");
        // Linking a clip to one of another link brings that whole link along: onto two tracks only, so no.
        assert!(!link(&mut p, &[ids[1], sounds[0]]));
        p.check().unwrap();
    }

    /// (start, end) of the sound linked to each picture, and of the picture.
    fn pairs(p: &Project, ids: &[ClipId]) -> Vec<(f64, f64, f64, f64)> {
        ids.iter()
            .map(|&id| {
                let (c, snd) = (p.clip(id).unwrap(), p.clip(p.group(id)[1]).unwrap());
                (c.at.secs(), c.end().secs(), snd.at.secs() - c.at.secs(), snd.from.secs() - c.from.secs())
            })
            .collect()
    }

    #[test]
    fn moves_trims_and_deletes_together() {
        let (mut p, ids) = project(&[2.0, 2.0, 2.0]);
        let in_sync = |p: &Project| pairs(p, &ids).iter().all(|x| (x.2, x.3) == (0.0, 0.0));
        // A reorder: the first to after the second; the sounds do the same.
        assert!(move_clip(&mut p, ids[0], s(3.5)));
        assert_eq!(layout(&p), vec![(ids[1].0, 0.0, 2.0), (ids[0].0, 2.0, 4.0), (ids[2].0, 4.0, 6.0)]);
        assert!(in_sync(&p));
        // Moving the sound moves the picture.
        let snd = p.group(ids[2])[1];
        assert!(move_clip(&mut p, snd, s(8.0)));
        assert_eq!(p.clip(ids[2]).unwrap().at, s(8.0));
        // Trims: both edges go together.
        assert!(trim(&mut p, ids[2], Edge::Start, s(8.5)));
        assert!(trim(&mut p, snd, Edge::End, s(9.5)));
        assert_eq!((p.clip(ids[2]).unwrap().at, p.clip(ids[2]).unwrap().len), (s(8.5), s(1.0)));
        assert!(in_sync(&p));
        p.check().unwrap();
        // Ripple delete closes both tracks up.
        assert!(ripple_delete(&mut p, ids[1]));
        assert_eq!(layout(&p), vec![(ids[0].0, 0.0, 2.0), (ids[2].0, 6.5, 7.5)]);
        assert_eq!(p.tracks[1].clips.len(), 2);
        assert!(pairs(&p, &[ids[0], ids[2]]).iter().all(|x| (x.2, x.3) == (0.0, 0.0)));
        // Delete takes the sound too.
        assert!(delete(&mut p, ids[2]));
        assert_eq!((p.tracks[0].clips.len(), p.tracks[1].clips.len()), (1, 1));
        p.check().unwrap();
    }

    #[test]
    fn a_trim_stops_where_the_linked_clip_must() {
        let (mut p, ids) = project(&[4.0, 4.0]);
        // The second sound unlinked and moved to leave a 1 s gap before it; linked again.
        let snd = p.group(ids[1])[1];
        unlink(&mut p, snd);
        trim(&mut p, snd, Edge::Start, s(5.0));
        trim(&mut p, ids[1], Edge::Start, s(5.0));
        trim(&mut p, ids[0], Edge::End, s(3.0));
        assert!(link(&mut p, &[ids[1], snd]));
        // The first picture can only go 1 s later: as far as its sound can (the second sound starts at 5).
        let first_snd = p.group(ids[0])[1];
        assert_eq!(p.clip(first_snd).unwrap().end(), s(3.0));
        trim(&mut p, ids[0], Edge::End, s(10.0));
        assert_eq!((p.clip(ids[0]).unwrap().end(), p.clip(first_snd).unwrap().end()), (s(4.0), s(4.0)));
        p.check().unwrap();
    }

    #[test]
    fn unlinked_sound_moves_alone_and_crossfades_follow() {
        let (mut p, ids) = project(&[4.0, 4.0]);
        // A crossfade on the picture crossfades the sound too (both cut to make room).
        assert!(set_crossfade(&mut p, ids[1], s(1.0)));
        let snd = p.group(ids[1])[1];
        assert_eq!(p.clip(snd).unwrap().crossfade, s(1.0));
        assert_eq!(pairs(&p, &ids), vec![(0.0, 3.5, 0.0, 0.0), (3.5, 7.0, 0.0, 0.0)]);
        p.check().unwrap();
        // Unlinked, the sound moves on its own: 0.5 s later, onto a free place.
        assert!(unlink(&mut p, snd));
        assert!(move_clip(&mut p, snd, s(10.0)));
        assert_eq!((p.clip(ids[1]).unwrap().at, p.clip(snd).unwrap().at), (s(3.5), s(10.0)));
        // Its picture keeps its crossfade, the sound lost its (moved away).
        assert_eq!((p.clip(ids[1]).unwrap().crossfade, p.clip(snd).unwrap().crossfade), (s(1.0), Time::ZERO));
        p.check().unwrap();
    }

    #[test]
    fn a_crossfade_where_the_sound_has_none_keeps_them_together() {
        // The first file has no sound: its picture's crossfade into the second
        // has no sound to cross from, so the second's sound is cut and moved as its picture.
        let mut p = Project::new("t");
        let mut quiet = crate::project::tests::media("quiet", 4.0);
        quiet.audio = false;
        let q = p.add_media(quiet);
        let a = p.add_media(crate::project::tests::media("a", 4.0));
        add(&mut p, q, None);
        let pic = add(&mut p, a, None).unwrap();
        assert!(set_crossfade(&mut p, pic, s(1.0)));
        let snd = p.clip(p.group(pic)[1]).unwrap().clone();
        let c = p.clip(pic).unwrap();
        assert_eq!((snd.at, snd.from, snd.len, snd.crossfade), (c.at, c.from, c.len, Time::ZERO));
        assert_eq!(c.at, s(3.5));
        p.check().unwrap();
    }

    #[test]
    fn a_linked_picture_never_lands_on_another() {
        // The second picture on video track 2 at 4 s, a picture without sound on it at 10 s.
        let (mut p, ids) = project(&[4.0, 4.0]);
        move_to_track(&mut p, ids[1], 1, s(4.0));
        let m = p.media[0].id;
        let other = add(&mut p, m, Some(s(20.0))).unwrap();
        move_to_track(&mut p, other, 1, s(10.0));
        let other_sound = p.group(other)[1];
        unlink(&mut p, other);
        delete(&mut p, other_sound);
        // The second picture's sound to 9 s is free on its track, but its picture would cover the one at 10 s.
        let snd = p.group(ids[1])[1];
        let before = p.clone();
        assert!(!move_clip(&mut p, snd, s(9.0)));
        assert_eq!(p, before, "nothing changed");
        assert!(move_clip(&mut p, snd, s(5.0)), "where both fit it moves");
        assert_eq!(p.clip(ids[1]).unwrap().at, s(5.0));
        p.check().unwrap();
    }
}
