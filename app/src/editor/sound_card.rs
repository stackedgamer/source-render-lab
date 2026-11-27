// Playback's sound on the sound card: the default output, in the format it asks
// for (rate, channels, sample type), so any card plays without the system
// converting or refusing. When the speakers change or vanish it opens the new
// default; while there is none, the sound is taken at the computer's pace so the
// picture keeps moving.

use super::sound_out::Ring;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};
use srl_editor::mix::RATE;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The sound playing; dropping it stops the sound.
pub(crate) struct Card {
    stop: Arc<AtomicBool>,
}

impl Drop for Card {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Starts playing `ring` on the default output, following it as it changes.
pub(crate) fn open(ring: Arc<Ring>) -> Card {
    let stop = Arc::new(AtomicBool::new(false));
    let card = Card { stop: stop.clone() };
    // The stream lives on this thread: on some systems it can't move between threads.
    std::thread::spawn(move || {
        let mut said = false;
        while !stop.load(Ordering::SeqCst) {
            let lost = Arc::new(AtomicBool::new(false));
            match start(&ring, lost.clone()) {
                Ok(stream) => {
                    said = false;
                    while !stop.load(Ordering::SeqCst) && !lost.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    drop(stream);
                }
                Err(e) => {
                    if !said {
                        eprintln!("sound card: {e} Playing silently until one is there.");
                        said = true;
                    }
                    take_silently(&ring, &stop, Duration::from_secs(1));
                }
            }
        }
    });
    card
}

/// Takes the sound at the computer's pace for `how_long` (or until `stop`), so the clock runs without a card.
fn take_silently(ring: &Ring, stop: &AtomicBool, how_long: Duration) {
    let t0 = Instant::now();
    let mut taken = 0u64;
    let mut scratch = Vec::new();
    ring.set_unheard(0);
    while t0.elapsed() < how_long && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(10));
        let due = (t0.elapsed().as_secs_f64() * RATE as f64) as u64;
        scratch.resize(2 * (due - taken) as usize, 0.0);
        ring.pull(&mut scratch);
        taken = due;
    }
}

/// Opens the default output in its own format; `lost` is set when it stops for good.
fn start(ring: &Arc<Ring>, lost: Arc<AtomicBool>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("No sound output.")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let conv = Convert::new(config.sample_rate, config.channels as usize);
    use cpal::SampleFormat as F;
    let stream = match supported.sample_format() {
        F::F32 => build::<f32>(&device, config, conv, ring.clone(), lost),
        F::F64 => build::<f64>(&device, config, conv, ring.clone(), lost),
        F::I16 => build::<i16>(&device, config, conv, ring.clone(), lost),
        F::I24 => build::<cpal::I24>(&device, config, conv, ring.clone(), lost),
        F::I32 => build::<i32>(&device, config, conv, ring.clone(), lost),
        F::U16 => build::<u16>(&device, config, conv, ring.clone(), lost),
        F::U8 => build::<u8>(&device, config, conv, ring.clone(), lost),
        other => return Err(format!("Its sample format {other} isn't supported.")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut conv: Convert,
    ring: Arc<Ring>,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let mut mixed = Vec::new();
    device
        .build_output_stream(
            config,
            move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                let ts = info.timestamp();
                let delay = ts.playback.duration_since(ts.callback).as_secs_f64();
                conv.fill(&ring, out, &mut mixed, delay);
            },
            move |e: cpal::Error| {
                use cpal::ErrorKind as K;
                // Rerouted, a dropout or no real-time priority: it still plays.
                if !matches!(e.kind(), K::DeviceChanged | K::Xrun | K::RealtimeDenied) {
                    eprintln!("sound card: {e} Opening it again.");
                    lost.store(true, Ordering::SeqCst);
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Turns the mixer's stereo at its rate into the card's rate and channels.
/// Rates differ only on cards that ask for another (44.1 kHz, say); linear
/// interpolation is enough for listening while editing (export never passes here).
struct Convert {
    /// Mixer frames per card frame.
    step: f64,
    channels: usize,
    /// Mixer frames taken but not yet passed (the first one is at `pos`'s whole part).
    held: Vec<[f32; 2]>,
    pos: f64,
}

impl Convert {
    fn new(card_rate: u32, channels: usize) -> Self {
        Convert { step: RATE as f64 / card_rate as f64, channels, held: Vec::new(), pos: 0.0 }
    }

    /// Fills `out` for the card; `delay` is the card's own, in seconds.
    fn fill<T: Sample + FromSample<f32>>(&mut self, ring: &Ring, out: &mut [T], mixed: &mut Vec<f32>, delay: f64) {
        let frames = out.len() / self.channels;
        if frames == 0 {
            return;
        }
        // Mixer frames up to the last card frame's right neighbour.
        let need = (self.pos + (frames - 1) as f64 * self.step) as usize + 2;
        if need > self.held.len() {
            mixed.resize(2 * (need - self.held.len()), 0.0);
            ring.pull(mixed);
            self.held.extend(mixed.as_chunks::<2>().0);
        }
        for (i, frame) in out.chunks_exact_mut(self.channels).enumerate() {
            let x = self.pos + i as f64 * self.step;
            let (k, f) = (x as usize, (x - x.floor()) as f32);
            let (a, b) = (self.held[k], self.held[k + 1]);
            let (l, r) = (a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f);
            match frame {
                [m] => *m = T::from_sample((l + r) * 0.5),
                [fl, fr, rest @ ..] => {
                    (*fl, *fr) = (T::from_sample(l), T::from_sample(r));
                    rest.iter_mut().for_each(|s| *s = T::from_sample(0.0));
                }
                [] => {}
            }
        }
        self.pos += frames as f64 * self.step;
        let gone = self.pos as usize;
        self.held.drain(..gone);
        self.pos -= gone as f64;
        // Not heard yet: the card's delay, this buffer, and what's held for the next.
        let unheard = delay * RATE as f64 + frames as f64 * self.step + (self.held.len() as f64 - self.pos);
        ring.set_unheard(unheard as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring holding `secs` of a stereo sine at `hz` (left) and its negative (right).
    fn sine(hz: f64, secs: f64) -> Ring {
        let ring = Ring::default();
        let n = (secs * RATE as f64) as usize;
        let s: Vec<f32> = (0..n)
            .flat_map(|i| {
                let v = (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() as f32;
                [v, -v]
            })
            .collect();
        ring.push_for_test(&s);
        ring
    }

    fn crossings(s: impl Iterator<Item = f32>) -> usize {
        let v: Vec<f32> = s.collect();
        v.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn same_rate_passes_unchanged() {
        let ring = sine(440.0, 0.1);
        let mut copy = vec![0.0; 2 * 4800];
        sine(440.0, 0.1).pull(&mut copy);
        let mut conv = Convert::new(RATE, 2);
        let (mut out, mut mixed) = (vec![0.0f32; 2 * 480], Vec::new());
        for c in 0..9 {
            conv.fill(&ring, &mut out, &mut mixed, 0.0);
            assert_eq!(out, copy[c * 960..(c + 1) * 960]);
        }
    }

    #[test]
    fn another_rate_keeps_the_pitch_and_the_clock() {
        let ring = sine(440.0, 1.2);
        let mut conv = Convert::new(44_100, 2);
        let (mut out, mut mixed) = (vec![0.0f32; 2 * 441], Vec::new());
        let mut left = Vec::new();
        for _ in 0..100 {
            conv.fill(&ring, &mut out, &mut mixed, 0.0);
            left.extend(out.chunks(2).map(|f| f[0]));
        }
        assert_eq!(left.len(), 44_100);
        assert!((439..=441).contains(&crossings(left.into_iter())));
        // One second handed to the card; its last buffer (10 ms) is still to be heard.
        assert!((ring.secs() - 0.99).abs() < 0.001, "{}", ring.secs());
    }

    #[test]
    fn mono_and_surround() {
        let ring = sine(440.0, 0.1);
        let mut conv = Convert::new(RATE, 1);
        let (mut out, mut mixed) = (vec![1.0f32; 480], Vec::new());
        conv.fill(&ring, &mut out, &mut mixed, 0.0);
        assert!(out.iter().all(|s| s.abs() < 1e-6), "left and right cancel");
        let mut conv = Convert::new(RATE, 6);
        let mut out = vec![1i16; 6 * 480];
        conv.fill(&ring, &mut out, &mut mixed, 0.0);
        assert!(out.chunks(6).all(|f| (f[0] as i32 + f[1] as i32).abs() <= 1 && f[2..] == [0; 4]));
        assert!(out.chunks(6).any(|f| f[0] > 1000), "{:?}", &out[..12]);
    }
}
