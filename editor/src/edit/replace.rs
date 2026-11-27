// A file made again (a render with another camera or slow motion): its clips show the new file, the timeline after them moving along.

use super::floor;
use crate::project::{Media, MediaId, Project};
use crate::time::Time;

/// Puts `new` in place of media `id`. Each clip of it shows the same moments
/// of the new file (`map`: old file time to new), so a part of a render stays
/// that part; it grows or shrinks by what the new file adds there (slow
/// motion), and everything after it on the timeline moves along by as much.
/// Keys on the file's time move with `map` too.
pub fn replace_media(p: &mut Project, id: MediaId, new: Media, map: impl Fn(Time) -> Time) -> bool {
    let Some(i) = p.media.iter().position(|m| m.id == id) else { return false };
    let duration = new.duration;
    p.media[i] = Media { id, ..new };
    // Each stretch of the timeline a clip of it took (a picture and its linked sound share one), and by how much it changes.
    let mut spans: Vec<(Time, Time, Time)> = vec![];
    let mut changed = vec![];
    for (t, track) in p.tracks.iter().enumerate() {
        for (k, c) in track.clips.iter().enumerate().filter(|(_, c)| c.media == id) {
            let mut n = c.clone();
            let (s0, s1) = (c.from, c.source_end());
            let at_key = |keys: &mut Vec<(Time, f64)>| keys.iter_mut().for_each(|(t, _)| *t = map(*t));
            n.from = map(s0).clamp(Time::ZERO, duration);
            for s in
                [&mut n.placement.x, &mut n.placement.y, &mut n.placement.size, &mut n.placement.opacity, &mut n.speed]
            {
                at_key(&mut s.keys);
            }
            let end = map(s1).clamp(n.from, duration);
            n.len = floor(p, n.timeline(end) - n.at).max(p.rate.at(1));
            if !spans.iter().any(|s| s.0 == c.at && s.1 == c.end()) {
                spans.push((c.at, c.end(), n.len - c.len));
            }
            changed.push((t, k, n));
        }
    }
    for (t, k, n) in changed {
        p.tracks[t].clips[k] = n;
    }
    let shift = |t: Time| spans.iter().filter(|s| s.1 <= t).fold(Time::ZERO, |a, s| a + s.2);
    for track in &mut p.tracks {
        for c in &mut track.clips {
            c.at = c.at + shift(c.at);
        }
    }
    if let Some((a, b)) = p.range {
        p.range = Some((a + shift(a), b + shift(b)));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::add;
    use crate::project::Media;
    use crate::time::Rate;
    use std::path::PathBuf;

    fn media(id: u32, secs: f64) -> Media {
        Media {
            id: MediaId(id),
            path: PathBuf::from(format!("/r{id}.mkv")),
            duration: Time::from_secs(secs),
            rate: Rate::new(60, 1),
            width: 1920,
            height: 1080,
            video: true,
            audio: true,
            origin: None,
            title: None,
        }
    }

    #[test]
    fn a_longer_render_pushes_what_follows() {
        let mut p = Project::new("t");
        let a = p.add_media(media(0, 10.0));
        let b = p.add_media(media(1, 5.0));
        let first = add(&mut p, a, None).unwrap();
        let second = add(&mut p, b, None).unwrap();
        assert_eq!(p.clip(second).unwrap().at, Time::from_secs(10.0));
        // The new render: 4 s longer, all of it after the first 2 s (slow motion from there).
        let map = |t: Time| if t <= Time::from_secs(2.0) { t } else { t + Time::from_secs(4.0) };
        assert!(replace_media(&mut p, a, media(9, 14.0), map));
        let c = p.clip(first).unwrap();
        assert_eq!((c.from, c.len), (Time::ZERO, Time::from_secs(14.0)));
        assert_eq!(p.clip(second).unwrap().at, Time::from_secs(14.0));
        // Its sound, linked, the same.
        let sounds: Vec<_> = p.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.media == a).collect();
        assert_eq!(sounds.len(), 2);
        assert!(sounds.iter().all(|c| c.len == Time::from_secs(14.0)));
        p.check().unwrap();
    }
}
