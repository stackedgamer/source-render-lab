// Title edits: adding one, changing its text and look, and dropping titles no clip uses.

use super::{link::linked_edit, place};
use crate::project::{Clip, ClipId, Media, MediaId, Project, Title, TITLE_LONG};
use crate::time::Time;

/// Adds a title `len` long at `at` on the titles track.
pub fn add_title(p: &mut Project, title: Title, at: Time, len: Time) -> Option<ClipId> {
    let len = p.rate.snap(len).max(p.rate.frame());
    let media = p.add_media(Media::of_title(title, p.rate));
    let track = p.track_for(media);
    let id = ClipId(p.fresh_id());
    let from = p.rate.snap(Time::from_secs(TITLE_LONG / 2.0));
    let at = p.rate.snap(at).max(Time::ZERO);
    // Titles moved later to make room bring what is linked to them.
    linked_edit(p, |p| {
        place(&mut p.tracks[track], Clip::new(id, media, from, len, at));
        true
    })
    .then_some(id)
}

/// A title clip's text and look.
pub fn set_title(p: &mut Project, id: ClipId, title: Title) -> bool {
    let Some(c) = p.clip(id).cloned() else { return false };
    let Some(m) = p.media.iter_mut().find(|m| m.id == c.media && m.title.is_some()) else { return false };
    let changed = m.title.as_ref() != Some(&title);
    m.title = Some(title);
    changed
}

/// Titles no clip uses any more go (each title clip has its own).
pub(super) fn drop_unused_titles(p: &mut Project) {
    let used: Vec<MediaId> = p.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.media)).collect();
    p.media.retain(|m| m.title.is_none() || used.contains(&m.id));
}

#[cfg(test)]
mod tests {
    use super::super::tests::{project, s};
    use super::super::*;
    use crate::project::Title;

    #[test]
    fn titles_have_their_own_track_and_text() {
        let (mut p, _) = project(&[4.0]);
        let t = add_title(&mut p, Title::new("Hello"), s(1.0), s(2.0)).unwrap();
        assert_eq!(p.find(t), Some((2, 0)));
        // Lengthened either way: a title has no file ends.
        trim(&mut p, t, Edge::Start, s(0.0));
        trim(&mut p, t, Edge::End, s(30.0));
        assert_eq!((p.clip(t).unwrap().at, p.clip(t).unwrap().end()), (s(0.0), s(30.0)));
        let right = split(&mut p, s(10.0)).into_iter().find(|&c| p.find(c).unwrap().0 == 2).unwrap();
        assert!(set_title(&mut p, right, Title::new("World")));
        let text = |c: ClipId| p.media(p.clip(c).unwrap().media).unwrap().title.as_ref().unwrap().text.clone();
        assert_eq!((text(t), text(right)), ("Hello".to_string(), "World".to_string()));
        assert_eq!(p.media.len(), 3);
        delete(&mut p, right);
        assert_eq!(p.media.len(), 2, "its title went with it");
        p.check().unwrap();
    }
}
