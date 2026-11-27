// The project as plain data: media (media.rs: files, and titles made here), tracks, clips.
// Edits (edit/) are the only way it changes; file.rs reads and writes it.

mod check;
mod colour;
pub mod file;
mod look;
mod media;
mod placement;
mod presence;
mod speed;
mod title;
mod upgrade;

pub use colour::{tint, Colour, Grade, Wheel, WHEEL_ANGLES};
pub use look::{Effect, Look, RATIOS};
pub use media::{Media, MediaId, Origin};
pub use placement::{Keyed, Place, Placement, Setting};
pub use presence::{ramp, Presence};
pub use speed::{speed_value, SPEED_RANGE};
pub use title::{Title, TITLE_LONG};

use crate::time::{Rate, Time};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ClipId(pub u32);

/// A part of a media file placed on a track: from `from` in its file, `len`
/// long at `at` on the timeline, its file played at `speed` (`speed.rs`); its
/// sound at `volume` percent; its picture and sound faded in and out over
/// those lengths; `crossfade` long blending in from the clip before it; its
/// picture placed (position, size, opacity) by `placement`. On a video track a
/// clip is a file's picture, on a sound track its sound (a video file's or a
/// sound-only file's): volume counts on sound tracks only, fades fade what the
/// clip has (picture to black, sound to silence).
#[derive(Clone, PartialEq, Debug)]
pub struct Clip {
    pub id: ClipId,
    pub media: MediaId,
    /// Where in its file it starts.
    pub from: Time,
    /// How long it is on the timeline (its file goes by faster or slower with its speed).
    pub len: Time,
    pub at: Time,
    pub volume: u16,
    pub fade_in: Time,
    pub fade_out: Time,
    /// The crossfade from the clip before (which ends where this one starts),
    /// centred on the cut: this clip shows its first half early, the one before
    /// carries on for the second half. Both need that much file past the cut.
    pub crossfade: Time,
    pub placement: Placement,
    /// Percent; keys on the file's time ramp it (as placement's).
    pub speed: Keyed,
    /// A video clip's colour (`colour.rs`); a sound clip or a title keeps it neutral.
    pub colour: Colour,
    /// A video clip's look effects (`look.rs`: glow, vignette, grain, clarity, bars); others keep it neutral.
    pub look: Look,
    /// Clips with the same number are linked (a picture and its sound, or any
    /// tied with Link): they move, trim and delete together, each on its own
    /// track. None: on its own.
    pub link: Option<u32>,
}

pub const MAX_VOLUME: u16 = 400;

impl Clip {
    pub fn new(id: ClipId, media: MediaId, from: Time, len: Time, at: Time) -> Clip {
        Clip {
            id,
            media,
            from,
            len,
            at,
            volume: 100,
            fade_in: Time::ZERO,
            fade_out: Time::ZERO,
            crossfade: Time::ZERO,
            placement: Placement::default(),
            speed: Keyed::fixed(100.0),
            colour: Colour::default(),
            look: Look::default(),
            link: None,
        }
    }

    /// How far faded in or out the clip is `into` it: 0 to 1.
    pub fn fade(&self, into: Time) -> f32 {
        let mut g = 1.0;
        if self.fade_in > Time::ZERO {
            g *= ramp(into.0 as f64 / self.fade_in.0 as f64);
        }
        if self.fade_out > Time::ZERO {
            g *= ramp((self.len - into).0 as f64 / self.fade_out.0 as f64);
        }
        g
    }

    /// The sound's gain `into` the clip: volume and fades.
    pub fn gain(&self, into: Time) -> f32 {
        self.volume as f32 / 100.0 * self.fade(into)
    }

    pub fn end(&self) -> Time {
        self.at + self.len
    }
}

/// In this order in a project: the video tracks, the sound tracks, the titles.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum TrackKind {
    /// Pictures. The first at the back: each one after it is in front of it.
    Video,
    /// Sound: video files' sound and sound-only files (music), mixed together.
    Audio,
    /// Titles, drawn over the video.
    Text,
}

/// Clips sorted by `at`, never overlapping.
#[derive(Clone, PartialEq, Debug)]
pub struct Track {
    pub kind: TrackKind,
    pub clips: Vec<Clip>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Project {
    pub name: String,
    /// The timeline's (and the export's) frame rate and size: the first media's.
    pub rate: Rate,
    pub width: u32,
    pub height: u32,
    pub media: Vec<Media>,
    pub tracks: Vec<Track>,
    pub next_id: u32,
    /// The part of the timeline the export makes (from, to); None: all of it.
    pub range: Option<(Time, Time)>,
}

impl Project {
    pub fn new(name: &str) -> Project {
        Project {
            name: name.to_string(),
            rate: Rate::new(60, 1),
            width: 1920,
            height: 1080,
            media: vec![],
            tracks: vec![
                Track { kind: TrackKind::Video, clips: vec![] },
                Track { kind: TrackKind::Audio, clips: vec![] },
                Track { kind: TrackKind::Text, clips: vec![] },
            ],
            next_id: 1,
            range: None,
        }
    }

    pub fn fresh_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn media(&self, id: MediaId) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }

    /// The media for this file, adding it (with the size and rate of the
    /// project's first media) if the project doesn't have it yet.
    pub fn add_media(&mut self, mut m: Media) -> MediaId {
        if let Some(have) = self.media.iter().find(|x| x.path == m.path && m.title.is_none()) {
            return have.id;
        }
        if m.video && self.media.iter().all(|x| !x.video) && self.tracks.iter().all(|t| t.clips.is_empty()) {
            (self.rate, self.width, self.height) = (m.rate, m.width, m.height);
        }
        m.id = MediaId(self.fresh_id());
        let id = m.id;
        self.media.push(m);
        id
    }

    /// What the export makes: the range, held to the timeline, or all of it.
    pub fn span(&self) -> (Time, Time) {
        let end = self.duration();
        match self.range {
            Some((a, b)) if a.min(end) < b.min(end) => (a.min(end), b.min(end)),
            _ => (Time::ZERO, end),
        }
    }

    /// (track index, position in it) of a clip.
    pub fn find(&self, id: ClipId) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(t, tr)| tr.clips.iter().position(|c| c.id == id).map(|k| (t, k)))
    }

    /// The project without its effects: every clip's colour, detail and look
    /// back to the file's own (the viewer's Effects switch). Edits stay:
    /// what is where, placement, speed, fades, crossfades, titles. A new
    /// effect is taken off here too.
    pub fn without_effects(&self) -> Project {
        let mut p = self.clone();
        p.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()).for_each(|c| {
            c.colour = Colour::default();
            c.look = Look::default();
        });
        p
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.find(id).map(|(t, k)| &self.tracks[t].clips[k])
    }

    /// Where the last clip ends (a crossfade ends inside the clip after it).
    pub fn duration(&self) -> Time {
        self.tracks.iter().filter_map(|t| t.clips.last()).map(|c| c.end()).max().unwrap_or(Time::ZERO)
    }

    /// How many video tracks there are (they come first, the first at the back).
    pub fn video_tracks(&self) -> usize {
        self.tracks_of(TrackKind::Video).len()
    }

    /// The indices of the tracks of one kind (video, then sound, then titles).
    pub fn tracks_of(&self, kind: TrackKind) -> std::ops::Range<usize> {
        let start = self.tracks.iter().filter(|t| t.kind < kind).count();
        start..start + self.tracks.iter().filter(|t| t.kind == kind).count()
    }

    /// Whether a media file's clips can go on a kind of track: pictures on
    /// video tracks, any sound on sound tracks, titles on the titles track.
    pub fn fits(kind: TrackKind, m: &Media) -> bool {
        match kind {
            // A title on a video track sits in the stack there: under the video tracks above it.
            TrackKind::Video => m.video || m.title.is_some(),
            TrackKind::Audio => m.audio && m.title.is_none(),
            TrackKind::Text => m.title.is_some(),
        }
    }

    /// A new empty track: a video track in front of the others, a sound track
    /// under the others. Its index.
    pub fn insert_track(&mut self, kind: TrackKind) -> usize {
        let at = self.tracks_of(kind).end;
        self.tracks.insert(at, Track { kind, clips: vec![] });
        at
    }

    /// The track a media file's clips go on when added: a picture on the first
    /// video track, a title on the titles track, a sound-only file on the
    /// first sound track without linked clips (videos' sound), else a new one.
    pub fn track_for(&mut self, media: MediaId) -> usize {
        let Some(m) = self.media(media) else { return 0 };
        let kind = if m.video {
            TrackKind::Video
        } else if m.title.is_some() {
            TrackKind::Text
        } else {
            TrackKind::Audio
        };
        let mut run = self.tracks_of(kind);
        let pick = match kind {
            TrackKind::Audio => run.find(|&k| self.tracks[k].clips.iter().all(|c| c.link.is_none())),
            _ => run.next(),
        };
        pick.unwrap_or_else(|| self.insert_track(kind))
    }

    /// The first sound track with nothing from `at` to `end` (a new one if none).
    pub fn free_sound_track(&mut self, at: Time, end: Time) -> usize {
        let free = |t: &Track| t.clips.iter().all(|c| c.end() <= at || end <= c.at);
        let found = self.tracks_of(TrackKind::Audio).find(|&k| free(&self.tracks[k]));
        found.unwrap_or_else(|| self.insert_track(TrackKind::Audio))
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        let (t, k) = self.find(id)?;
        Some(&mut self.tracks[t].clips[k])
    }

    /// A clip and every clip linked to it (just itself if it isn't linked).
    pub fn group(&self, id: ClipId) -> Vec<ClipId> {
        match self.clip(id).map(|c| c.link) {
            None => vec![],
            Some(None) => vec![id],
            Some(Some(g)) => {
                self.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.link == Some(g)).map(|c| c.id).collect()
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A 60 fps, 10 s, 1080p media file for tests.
    pub(crate) fn media(name: &str, secs: f64) -> Media {
        Media {
            id: MediaId(0),
            path: PathBuf::from(format!("/videos/{name}.mkv")),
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

    /// A sound-only file (music).
    pub(crate) fn music(name: &str, secs: f64) -> Media {
        Media {
            width: 0,
            height: 0,
            video: false,
            path: PathBuf::from(format!("/music/{name}.mp3")),
            ..media(name, secs)
        }
    }

    #[test]
    fn first_media_sets_rate_and_size() {
        let mut p = Project::new("t");
        let mut m = media("a", 10.0);
        m.rate = Rate::new(30, 1);
        m.width = 1280;
        let a = p.add_media(m.clone());
        assert_eq!((p.rate, p.width), (Rate::new(30, 1), 1280));
        assert_eq!(p.add_media(m), a, "the same file is one media");
        let mut b = media("b", 5.0);
        b.width = 3840;
        p.add_media(b);
        assert_eq!(p.width, 1280, "later media don't change it");
    }

    #[test]
    fn music_goes_on_a_sound_track_and_sets_nothing() {
        let mut p = Project::new("t");
        let m = p.add_media(music("song", 60.0));
        assert_eq!((p.width, p.rate), (1920, Rate::new(60, 1)));
        assert_eq!(p.track_for(m), 1);
        let v = p.add_media(media("a", 2.0));
        assert_eq!(p.track_for(v), 0);
        // A sound track holding videos' sound (linked clips) isn't music's.
        p.tracks[1]
            .clips
            .push(Clip { link: Some(7), ..Clip::new(ClipId(9), v, Time::ZERO, Time::from_secs(1.0), Time::ZERO) });
        assert_eq!(p.track_for(m), 2);
        assert_eq!((p.tracks_of(TrackKind::Audio), p.tracks_of(TrackKind::Text)), (1..3, 3..4));
    }

    #[test]
    fn gain_follows_volume_and_fades() {
        let mut c = Clip::new(ClipId(1), MediaId(1), Time::ZERO, Time::from_secs(4.0), Time::ZERO);
        c.volume = 50;
        assert_eq!(c.gain(Time::from_secs(2.0)), 0.5);
        c.fade_in = Time::from_secs(1.0);
        c.fade_out = Time::from_secs(2.0);
        assert_eq!(c.gain(Time::ZERO), 0.0);
        assert_eq!(c.gain(Time::from_secs(0.5)), 0.25, "halfway up the smooth ramp");
        assert_eq!(c.gain(Time::from_secs(1.5)), 0.5);
        assert_eq!(c.gain(Time::from_secs(4.0)), 0.0);
    }
}
