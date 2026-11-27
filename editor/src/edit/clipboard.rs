// Copy and paste: clips (with what they are linked to) taken out as they are,
// and put back at a time as new clips, each on its own track if it is free
// there, else on the first free track of its kind, else a new one.

use crate::project::{Clip, ClipId, Media, Project, TrackKind};
use crate::time::Time;
use std::collections::HashMap;

/// Copied clips: each with its media (so pasting works in another project too),
/// the kind and number of the track it was on, and its start from the first one's.
#[derive(Clone, Debug, Default)]
pub struct Clipboard {
    clips: Vec<(TrackKind, usize, Clip, Media)>,
}

impl Clipboard {
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }
}

/// Copies `ids` and the clips linked to them.
pub fn copy(p: &Project, ids: &[ClipId]) -> Clipboard {
    let mut all: Vec<ClipId> = ids.iter().flat_map(|&id| p.group(id)).collect();
    all.sort();
    all.dedup();
    let first = all.iter().filter_map(|&id| p.clip(id)).map(|c| c.at).min().unwrap_or(Time::ZERO);
    let clips = all
        .into_iter()
        .filter_map(|id| {
            let (t, _) = p.find(id)?;
            let c = p.clip(id)?;
            let kind = p.tracks[t].kind;
            let lane = t - p.tracks_of(kind).start;
            Some((kind, lane, Clip { at: c.at - first, crossfade: Time::ZERO, ..c.clone() }, p.media(c.media)?.clone()))
        })
        .collect();
    Clipboard { clips }
}

/// Pastes the clipboard with its first clip at `at` (on the project's frames).
/// The new clips' ids, or none if they couldn't go in.
pub fn paste(p: &mut Project, board: &Clipboard, at: Time) -> Vec<ClipId> {
    let mut q = p.clone();
    let at = q.rate.snap(at).max(Time::ZERO);
    let mut links: HashMap<u32, u32> = HashMap::new();
    let mut made = vec![];
    for (kind, lane, c, m) in &board.clips {
        // A title gets its own text, so editing the copy leaves the original.
        let media = q.add_media(m.clone());
        let id = ClipId(q.fresh_id());
        let link = c.link.map(|g| *links.entry(g).or_insert_with(|| q.fresh_id()));
        let clip = Clip { id, media, at: at + c.at, link, ..c.clone() };
        let free = |q: &Project, t: usize| q.tracks[t].clips.iter().all(|o| o.end() <= clip.at || clip.end() <= o.at);
        let run = q.tracks_of(*kind);
        let own = run.start + lane;
        let track = if run.contains(&own) && free(&q, own) {
            own
        } else if let Some(t) = run.clone().find(|&t| free(&q, t)) {
            t
        } else if *kind == TrackKind::Text {
            // The titles track is taken there: a new video track in front looks the same.
            q.insert_track(TrackKind::Video)
        } else {
            q.insert_track(*kind)
        };
        let tr = &mut q.tracks[track];
        let k = tr.clips.partition_point(|o| o.at < clip.at);
        tr.clips.insert(k, clip);
        made.push(id);
    }
    if made.is_empty() || q.check().is_err() {
        return vec![];
    }
    *p = q;
    made
}

#[cfg(test)]
mod tests {
    use super::super::tests::{project, s};
    use super::super::*;
    use super::*;
    use crate::project::Title;

    #[test]
    fn a_picture_and_its_sound_pasted_linked_afresh() {
        let (mut p, ids) = project(&[2.0]);
        let board = copy(&p, &[ids[0]]);
        let made = paste(&mut p, &board, s(5.0));
        assert_eq!(made.len(), 2, "the picture and its sound");
        let c = p.clip(made[0]).unwrap();
        assert_eq!((c.at, p.find(made[0]).unwrap().0), (s(5.0), 0), "on its own track, free there");
        assert_ne!(c.link, p.clip(ids[0]).unwrap().link, "linked to each other, not to the original");
        assert_eq!(p.group(made[0]).len(), 2);
        p.check().unwrap();
        // Again at the same time: the tracks are taken, so new ones.
        let again = paste(&mut p, &board, s(5.0));
        assert_eq!(again.len(), 2);
        assert_eq!(p.video_tracks(), 2);
        p.check().unwrap();
    }

    #[test]
    fn titles_pasted_with_their_own_text() {
        let (mut p, _) = project(&[2.0]);
        let t = add_title(&mut p, Title::new("A"), s(0.0), s(1.0)).unwrap();
        let board = copy(&p, &[t]);
        let made = paste(&mut p, &board, s(1.0));
        assert_eq!(p.find(made[0]).map(|f| p.tracks[f.0].kind), Some(TrackKind::Text));
        let mut title = Title::new("B");
        title.style = p.media(p.clip(t).unwrap().media).unwrap().title.clone().unwrap().style;
        set_title(&mut p, made[0], title);
        assert_eq!(p.media(p.clip(t).unwrap().media).unwrap().title.as_ref().unwrap().text, "A");
        // Over the first: the titles track is taken, a new video track in front.
        let over = paste(&mut p, &board, s(0.5));
        assert_eq!(p.find(over[0]).map(|f| p.tracks[f.0].kind), Some(TrackKind::Video));
        p.check().unwrap();
    }
}
