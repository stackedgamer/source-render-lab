// The sound at any stretch of the timeline, mixed here (48 kHz stereo floats):
// every sound track's clips, each at its volume with its fades and crossfades,
// at its speed (stretch.rs keeps the pitch); for playback and the export.
// Video tracks are pictures only.

pub mod stretch;

use crate::project::{Clip, ClipId, Media, Project, TrackKind};
use crate::time::{Time, FLICKS};
use std::collections::HashMap;
use stretch::Stretch;

pub const RATE: u32 = 48_000;

/// Sample frames in `t` (exact: a flick divides 48 kHz).
pub fn samples(t: Time) -> usize {
    (t.0.max(0) as i128 * RATE as i128 / FLICKS as i128) as usize
}

/// The time of sample frame `n`.
pub fn at(n: usize) -> Time {
    Time((n as i128 * FLICKS as i128 / RATE as i128) as i64)
}

/// Where a media file's sound comes from: `sound(m, t, n)` gives `n` sample
/// frames of its sound from its time `t`.
pub type Sound<'a> = dyn FnMut(&Media, Time, usize) -> Vec<f32> + 'a;

/// Mixes the timeline, keeping each sped-up or slowed clip's stretch between
/// calls, so reading on in order carries on seamlessly.
#[derive(Default)]
pub struct Mixer {
    stretches: HashMap<ClipId, (Clip, Stretch)>,
}

impl Mixer {
    /// The timeline's sound from `from` to `to`, interleaved stereo.
    pub fn mix(&mut self, p: &Project, from: Time, to: Time, sound: &mut Sound) -> Vec<f32> {
        let mut out = vec![0.0f32; samples(to - from) * 2];
        for t in p.tracks_of(TrackKind::Audio) {
            for k in 0..p.tracks[t].clips.len() {
                let pr = p.presence(t, k);
                let (c, (s0, s1)) = (pr.clip, pr.span());
                let (a, b) = (s0.max(from), s1.min(to));
                let Some(m) = p.media(c.media).filter(|m| m.audio && a < b && c.volume > 0) else { continue };
                let (start, end) = (samples(a - from), samples(b - from));
                let part = if c.plain() {
                    sound(m, c.source(a), end - start)
                } else {
                    self.stretched(c, m, samples(a) as i64, end - start, sound)
                };
                let volume = c.volume as f32 / 100.0;
                let frames = out[start * 2..end * 2].as_chunks_mut::<2>().0.iter_mut().zip(part.as_chunks::<2>().0);
                for (i, (o, s)) in frames.enumerate() {
                    let g = volume * pr.weight(a + at(i));
                    o[0] += s[0] * g;
                    o[1] += s[1] * g;
                }
            }
        }
        out
    }

    /// `n` sample frames of a clip at its speed from timeline sample `o0`.
    fn stretched(&mut self, c: &Clip, m: &Media, o0: i64, n: usize, sound: &mut Sound) -> Vec<f32> {
        let (kept, st) = self.stretches.entry(c.id).or_insert_with(|| (c.clone(), Stretch::default()));
        // The clip changed since: start afresh.
        if kept != c {
            (*kept, *st) = (c.clone(), Stretch::default());
        }
        let time = |o: i64| Time((o as i128 * FLICKS as i128 / RATE as i128) as i64);
        let ideal = |o: i64| (c.source(time(o)).0 as i128 * RATE as i128).div_euclid(FLICKS as i128) as i64;
        let mut read = |s: i64, n: usize| {
            // Silence before the file's start.
            let lead = (-s).clamp(0, n as i64) as usize;
            let mut v = vec![0.0; lead * 2];
            if n > lead {
                v.extend(sound(m, time(s + lead as i64), n - lead));
            }
            v
        };
        st.render(o0, n, &ideal, &mut read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit;
    use crate::project::tests::{media, music};

    #[test]
    fn places_each_clips_sound() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 1.0));
        edit::add(&mut p, a, None);
        edit::add(&mut p, a, Some(Time::from_secs(2.0)));
        // Each media's sound is a constant 0.5; a clip's part is as long as asked.
        let mut asked = vec![];
        let v = Mixer::default().mix(&p, Time::from_secs(0.5), Time::from_secs(2.5), &mut |_, from, n| {
            asked.push((from.secs(), n));
            vec![0.5; n * 2]
        });
        assert_eq!(asked, vec![(0.5, 24_000), (0.0, 24_000)]);
        assert_eq!(v.len(), 2 * 96_000);
        assert_eq!((v[0], v[48_000], v[2 * 48_000 + 10], v[2 * 96_000 - 1]), (0.5, 0.0, 0.0, 0.5));
    }

    #[test]
    fn music_under_video_with_volume_and_fade() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 2.0));
        let v = edit::add(&mut p, a, None).unwrap();
        let s = p.add_media(music("song", 10.0));
        let m = edit::add(&mut p, s, None).unwrap();
        // The video's sound is its own clip, linked: the volume is on it.
        let snd = p.group(v)[1];
        edit::set_volume(&mut p, snd, 50);
        edit::set_fades(&mut p, m, Time::from_secs(1.0), Time::ZERO);
        let out = Mixer::default().mix(&p, Time::ZERO, Time::from_secs(3.0), &mut |_, _, n| vec![1.0; n * 2]);
        // At 0.5 s: the video's sound at half, the music halfway up its fade (0.5).
        assert!((out[2 * 24_000] - 1.0).abs() < 1e-3);
        // At 2.5 s: only the music, at full.
        assert_eq!(out[2 * 120_000], 1.0);
    }

    #[test]
    fn crossfade_hands_over() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 2.0));
        let b = p.add_media(media("b", 2.0));
        edit::add(&mut p, a, None);
        let c = edit::add(&mut p, b, None).unwrap();
        edit::set_crossfade(&mut p, c, Time::from_secs(1.0));
        // a's sound is 1, b's is -1 (left) / 2 (right): over the crossfade (1.0 to 2.0 s) a goes down as b comes up.
        let mut asked = vec![];
        let out = Mixer::default().mix(&p, Time::ZERO, Time::from_secs(3.0), &mut |m, from, n| {
            asked.push((m.id, from.secs(), n));
            if m.id == a {
                vec![1.0; n * 2]
            } else {
                [-1.0, 2.0].repeat(n)
            }
        });
        assert_eq!(asked, vec![(a, 0.0, 96_000), (b, 0.0, 96_000)], "a plays on past the cut, b starts early");
        let l = |s: f64| out[(s * 48_000.0) as usize * 2];
        assert_eq!((l(0.5), l(2.5)), (1.0, -1.0));
        assert!(l(1.5).abs() < 1e-3, "halfway: half of each");
        assert!(l(1.25) > 0.0 && l(1.75) < 0.0);
    }

    #[test]
    fn a_sped_up_clip_reads_its_file_in_order() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        let v = edit::add(&mut p, a, None).unwrap();
        edit::set_speed(&mut p, v, Time::ZERO, 200.0);
        assert_eq!(p.duration(), Time::from_secs(2.0));
        // The file: a 440 Hz tone. Read in 50 ms chunks, as playback does.
        let mut asked = vec![];
        let mut mixer = Mixer::default();
        let mut out = vec![];
        for k in 0..40 {
            let (a, b) = (Time::from_secs(k as f64 * 0.05), Time::from_secs((k + 1) as f64 * 0.05));
            out.extend(mixer.mix(&p, a, b, &mut |_, from, n| {
                asked.push((samples(from), n));
                (samples(from)..samples(from) + n)
                    .flat_map(|i| [(std::f64::consts::TAU * 440.0 * i as f64 / 48_000.0).sin() as f32; 2])
                    .collect()
            }));
        }
        assert_eq!(out.len(), 2 * 96_000);
        // Each read follows on from the one before: one stream through the file, to its end.
        assert!(asked.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0), "{asked:?}");
        let last = asked.last().unwrap();
        assert!(last.0 + last.1 >= 4 * 48_000 - 2000, "read up to the file's end: {last:?}");
        // The tone is still 440 Hz: about 880 rising zero crossings in the 2 s.
        let ups = out.chunks(2).collect::<Vec<_>>().windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
        assert!((878..=882).contains(&ups), "{ups}");
    }
}
