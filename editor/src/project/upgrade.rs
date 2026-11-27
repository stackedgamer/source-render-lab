// Older project files brought up to date when read. Before version 5 a video
// clip carried its own sound; now that sound is a clip of its own, linked.

use super::{Clip, ClipId, Placement, Project, TrackKind};

/// Each video clip with sound gets its sound as a linked clip on a sound track
/// (one per video track with sound, under the video tracks and above the
/// music), with the clip's volume, fades and crossfade; the picture keeps its
/// fades (they now fade the picture only) and its volume goes back to 100.
/// The music track, if it was empty, goes (a new one is a click away).
pub(super) fn sound_of_videos(p: &mut Project) {
    let mut next = p.tracks_of(TrackKind::Video).end;
    for v in p.tracks_of(TrackKind::Video) {
        let mut sounds = vec![];
        for k in 0..p.tracks[v].clips.len() {
            let c = p.tracks[v].clips[k].clone();
            if !p.media(c.media).is_some_and(|m| m.audio) {
                continue;
            }
            let (link, id) = (p.fresh_id(), ClipId(p.fresh_id()));
            sounds.push(Clip { id, placement: Placement::default(), link: Some(link), ..c });
            let pic = &mut p.tracks[v].clips[k];
            pic.link = Some(link);
            pic.volume = 100;
        }
        if !sounds.is_empty() {
            p.tracks.insert(next, super::Track { kind: TrackKind::Audio, clips: sounds });
            next += 1;
        }
    }
    while p.tracks_of(TrackKind::Audio).len() > 1 {
        let Some(k) = p.tracks_of(TrackKind::Audio).rev().find(|&k| p.tracks[k].clips.is_empty()) else { break };
        p.tracks.remove(k);
    }
    // A crossfade into a picture whose picture before had no sound has no sound to cross from.
    crate::edit::fit_crossfades(p);
}
