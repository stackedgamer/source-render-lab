// Tracks: added and removed as one likes (as Vegas), and moving a clip onto
// another track of its kind (or a new one). There is always a video track and
// a sound track.

use super::{link::linked_edit, place};
use crate::project::{ClipId, Project, TrackKind};
use crate::time::Time;

/// A new empty video track (in front of the others) or sound track (under the
/// others). Its index.
pub fn add_track(p: &mut Project, kind: TrackKind) -> Option<usize> {
    (kind != TrackKind::Text).then(|| p.insert_track(kind))
}

/// Removes an empty track; not the last video or sound track, nor the titles'.
pub fn remove_track(p: &mut Project, track: usize) -> bool {
    let Some(t) = p.tracks.get(track) else { return false };
    if !t.clips.is_empty() || t.kind == TrackKind::Text || p.tracks_of(t.kind).len() < 2 {
        return false;
    }
    p.tracks.remove(track);
    true
}

/// Moves track `from` to `to` among the tracks of its kind (video or sound),
/// its clips with it: a video track higher up is in front. The others shift
/// to make room.
pub fn move_track(p: &mut Project, from: usize, to: usize) -> bool {
    let Some(kind) = p.tracks.get(from).map(|t| t.kind) else { return false };
    if from == to || kind == TrackKind::Text || !p.tracks_of(kind).contains(&to) {
        return false;
    }
    let t = p.tracks.remove(from);
    p.tracks.insert(to, t);
    true
}

/// Moves a clip onto track `to` of its own kind (video or sound) to start at
/// `at`; `to` just past that kind's last track makes a new one there (a video
/// track in front, a sound track at the bottom). Its old place is left empty;
/// on the new track it goes there if that's free, else in at the nearest clip
/// edge (as `move_clip`). Its linked clips move in time by as much, each on
/// its own track; never onto a track holding one of them. A title also goes
/// between the titles track and the video tracks (just past the last video
/// track: a new one in front).
pub fn move_to_track(p: &mut Project, id: ClipId, to: usize, at: Time) -> bool {
    let Some((t, _)) = p.find(id) else { return false };
    let is_title = p.clip(id).and_then(|c| p.media(c.media)).is_some_and(|m| m.title.is_some());
    let video_end = p.tracks_of(TrackKind::Video).end;
    let kind = match (is_title, p.tracks.get(to)) {
        (true, _) if to == video_end => TrackKind::Video,
        (true, Some(tr)) if tr.kind != TrackKind::Audio => tr.kind,
        (true, _) => return false,
        (false, _) => p.tracks[t].kind,
    };
    let run = p.tracks_of(kind);
    let new_ok = kind != TrackKind::Text;
    if (!is_title && kind == TrackKind::Text) || !(run.start..run.end + new_ok as usize).contains(&to) {
        return false;
    }
    if to == t {
        return super::move_clip(p, id, at);
    }
    let link = p.clip(id).and_then(|c| c.link);
    if link.is_some() && p.tracks.get(to).is_some_and(|tr| tr.kind == kind && tr.clips.iter().any(|c| c.link == link)) {
        return false;
    }
    linked_edit(p, |p| {
        let Some((t, k)) = p.find(id) else { return false };
        let mut c = p.tracks[t].clips.remove(k);
        if let Some(next) = p.tracks[t].clips.get_mut(k) {
            next.crossfade = Time::ZERO;
        }
        let to = if to == run.end { p.insert_track(kind) } else { to };
        c.at = p.rate.snap(at).max(Time::ZERO);
        place(&mut p.tracks[to], c);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{project, s};
    use super::super::*;
    use crate::project::TrackKind;

    #[test]
    fn onto_a_new_track_and_back() {
        let (mut p, ids) = project(&[4.0, 4.0]);
        // The second picture up onto a new track in front, at 1 s: over the first.
        assert!(move_to_track(&mut p, ids[1], 1, s(1.0)));
        assert_eq!(p.video_tracks(), 2);
        assert_eq!(p.find(ids[1]), Some((1, 0)));
        assert_eq!(p.clip(ids[1]).unwrap().at, s(1.0));
        assert_eq!(p.tracks[0].clips.len(), 1, "its old place is left empty");
        // Its sound came along in time; the first sound track has the first clip's
        // sound there, so it went to a sound track of its own.
        let snd = p.group(ids[1])[1];
        assert_eq!((p.find(snd).unwrap().0, p.clip(snd).unwrap().at), (3, s(1.0)));
        assert_eq!(p.tracks.len(), 5, "two video tracks, two sound tracks, titles");
        p.check().unwrap();
        // Back down into the gap after the first clip: the tracks stay (as Vegas).
        assert!(move_to_track(&mut p, ids[1], 0, s(4.0)));
        assert_eq!((p.video_tracks(), p.find(ids[1])), (2, Some((0, 1))));
        assert_eq!(p.clip(snd).unwrap().at, s(4.0));
        // Not past the next new track, not onto a sound track, not titles.
        assert!(!move_to_track(&mut p, ids[1], 3, s(0.0)));
        // The sound down onto a new sound track; the picture moves along in time.
        assert!(move_to_track(&mut p, snd, 4, s(6.0)));
        assert_eq!((p.find(snd).unwrap().0, p.clip(ids[1]).unwrap().at), (4, s(6.0)));
        p.check().unwrap();
    }

    #[test]
    fn a_title_onto_a_video_track_and_back() {
        let (mut p, ids) = project(&[4.0]);
        let title = add_title(&mut p, crate::project::Title::new("T"), s(1.0), s(2.0)).unwrap();
        let text = p.tracks_of(TrackKind::Text).start;
        // Onto a new video track in front of the picture.
        assert!(move_to_track(&mut p, title, 1, s(1.0)));
        assert_eq!((p.video_tracks(), p.find(title).map(|f| f.0)), (2, Some(1)));
        p.check().unwrap();
        assert!(!move_to_track(&mut p, ids[0], text + 1, s(0.0)), "a picture not onto the titles track");
        let text = p.tracks_of(TrackKind::Text).start;
        assert!(move_to_track(&mut p, title, text, s(1.0)));
        assert_eq!(p.find(title).map(|f| p.tracks[f.0].kind), Some(TrackKind::Text));
        p.check().unwrap();
    }

    #[test]
    fn tracks_reordered_within_their_kind() {
        let (mut p, ids) = project(&[4.0]);
        add_track(&mut p, TrackKind::Video);
        add_track(&mut p, TrackKind::Audio);
        // Video 1 (with the clip) to the front; its sound to the bottom.
        assert!(move_track(&mut p, 0, 1));
        assert_eq!(p.find(ids[0]), Some((1, 0)));
        let snd = p.group(ids[0])[1];
        assert!(move_track(&mut p, 2, 3));
        assert_eq!(p.find(snd).map(|f| f.0), Some(3));
        assert!(!move_track(&mut p, 1, 2), "not among the sound tracks");
        assert!(!move_track(&mut p, 4, 3), "not the titles");
        assert!(!move_track(&mut p, 0, 0));
        p.check().unwrap();
    }

    #[test]
    fn tracks_added_and_removed() {
        let (mut p, ids) = project(&[4.0]);
        assert_eq!(add_track(&mut p, TrackKind::Video), Some(1));
        assert_eq!(add_track(&mut p, TrackKind::Audio), Some(3));
        assert_eq!(add_track(&mut p, TrackKind::Text), None);
        assert!(!remove_track(&mut p, 0), "the first video track holds a clip");
        assert!(remove_track(&mut p, 1));
        assert!(!remove_track(&mut p, 0) && !remove_track(&mut p, 3), "one holds a clip, the other is the titles'");
        assert!(remove_track(&mut p, 2), "an empty second sound track");
        delete(&mut p, ids[0]);
        assert!(!remove_track(&mut p, 0) && !remove_track(&mut p, 1), "always a video and a sound track");
        p.check().unwrap();
    }
}
