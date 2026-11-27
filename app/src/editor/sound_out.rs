// Playback's sound: a thread mixes the timeline (srl_editor::mix) a little ahead
// into a buffer the sound card takes from (sound_card.rs). The samples taken are
// the clock the picture follows, so picture and sound stay together; without a
// card they are taken at the computer's pace, silently.

use srl_editor::media::sound::Sounds;
use srl_editor::mix::{self, RATE};
use srl_editor::project::Project;
use srl_editor::time::Time;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How far ahead the sound is mixed.
const AHEAD: f64 = 0.3;
/// Mixed this much at a time.
const CHUNK: f64 = 0.05;

/// The mixed sound (stereo at the mixer's rate) waiting for the card, and how much it has played.
#[derive(Default)]
pub(crate) struct Ring {
    samples: Mutex<VecDeque<f32>>,
    /// Sample frames taken for the card.
    played: AtomicU64,
    /// Of those, frames not heard yet (still on their way through the card).
    unheard: AtomicU64,
    /// No more sound will come (the end of the timeline).
    done: AtomicBool,
}

impl Ring {
    /// Fills `out` (interleaved stereo); silence where the mixer is behind,
    /// which doesn't count as played.
    pub(crate) fn pull(&self, out: &mut [f32]) {
        let mut q = self.samples.lock().unwrap();
        let n = out.len().min(q.len()) & !1;
        for (o, s) in out.iter_mut().zip(q.drain(..n)) {
            *o = s;
        }
        out[n..].fill(0.0);
        self.played.fetch_add((n / 2) as u64, Ordering::SeqCst);
    }

    /// How many of the frames taken the card has yet to play.
    pub(crate) fn set_unheard(&self, frames: u64) {
        self.unheard.store(frames, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn push_for_test(&self, s: &[f32]) {
        self.samples.lock().unwrap().extend(s);
    }

    fn queued(&self) -> usize {
        self.samples.lock().unwrap().len() / 2
    }

    /// Seconds of the timeline heard since playback started: the clock the picture follows.
    pub(crate) fn secs(&self) -> f64 {
        let played = self.played.load(Ordering::SeqCst);
        // All played out at the end: the card's delay no longer holds the clock back.
        let over = self.done.load(Ordering::SeqCst) && self.queued() == 0;
        let heard = if over { played } else { played.saturating_sub(self.unheard.load(Ordering::SeqCst)) };
        heard as f64 / RATE as f64
    }
}

/// Mixes the timeline from `from` into `ring` until the end or `stop`.
pub(crate) fn mix_into(p: Project, from: Time, ring: Arc<Ring>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let (mut sounds, mut mixer) = (Sounds::default(), mix::Mixer::default());
        let (end, step) = (p.duration(), Time::from_secs(CHUNK));
        let mut a = from;
        while a < end && !stop.load(Ordering::SeqCst) {
            if ring.queued() as f64 > AHEAD * RATE as f64 {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let b = (a + step).min(end);
            let chunk = mixer.mix(&p, a, b, &mut |m, t, n| sounds.read(m, t, n));
            ring.samples.lock().unwrap().extend(chunk);
            a = b;
        }
        ring.done.store(true, Ordering::SeqCst);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_what_was_heard() {
        let ring = Ring::default();
        ring.samples.lock().unwrap().extend(vec![0.5; 2 * 4800]);
        let mut out = vec![0.0; 2 * 2400];
        ring.pull(&mut out);
        ring.set_unheard(480);
        assert_eq!(out[0], 0.5);
        // 2400 frames handed over, 480 of them still in the card: 1920 heard.
        assert_eq!(ring.secs(), 0.04);
        let mut out = vec![1.0; 2 * 4800];
        ring.pull(&mut out);
        assert_eq!((out[2 * 2400 - 1], out[2 * 2400]), (0.5, 0.0), "silence when the mixer is behind");
    }
}
