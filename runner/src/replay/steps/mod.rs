// Mixes the replay plugin's footsteps into the engine's recorded audio, each at its exact time.
//
// Played by the engine, footsteps land anywhere from 10 ms early to about 50 ms
// late (docs/replays.md). The plugin instead writes them to a file when
// playback is armed, and this adds each one at its time: the step on recorded
// frame f sounds (f - start frame) / tickrate seconds into the recording.
// The samples are found the way the game finds them: the map's packed files,
// the render's game folder, then the game's VPK archives and loose files.

pub mod archives;
pub mod wav;

use archives::{MapPak, Vpk};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use wav::{Audio, RATE};

/// The engine's gain for a footstep of volume 1.0, per output channel,
/// measured with fit(): the player's feet are below the in-eye camera, so the
/// sound comes from straight below at a short distance.
pub const GAIN: [f32; 2] = [0.506, 0.506];

enum Source {
    Pak(MapPak),
    Loose(PathBuf),
    Vpk(Box<Vpk>),
}

pub struct Sounds {
    sources: Vec<Source>,
    ffmpeg: PathBuf,
    cache: HashMap<(String, i32), Option<Vec<f32>>>,
    pub missing: Vec<String>,
}

impl Sounds {
    pub fn new(bsp: &Path, game_dir: &Path, install: &Path, ffmpeg: PathBuf) -> Sounds {
        let mut sources = vec![];
        if let Some(p) = MapPak::open(bsp) {
            sources.push(Source::Pak(p));
        }
        sources.push(Source::Loose(game_dir.to_path_buf()));
        sources.push(Source::Loose(game_dir.join("download")));
        let vpk = |rel: &str| Vpk::open(&install.join(rel)).ok().map(|v| Source::Vpk(Box::new(v)));
        sources.extend(vpk("cstrike/cstrike_pak_dir.vpk"));
        sources.push(Source::Loose(install.join("cstrike")));
        for rel in ["hl2/hl2_sound_misc_dir.vpk", "hl2/hl2_misc_dir.vpk", "hl2/hl2_sound_vo_english_dir.vpk"] {
            sources.extend(vpk(rel));
        }
        sources.push(Source::Loose(install.join("hl2")));
        Sounds { sources, ffmpeg, cache: HashMap::new(), missing: vec![] }
    }

    fn find(&self, sample: &str) -> Option<Vec<u8>> {
        // Leading characters are the engine's sound flags (e.g. ")" or "^").
        let name = sample.trim_start_matches(|c| "*#@<>^)}$!?&~`+%".contains(c)).replace('\\', "/").to_lowercase();
        let path = format!("sound/{name}");
        self.sources.iter().find_map(|s| match s {
            Source::Pak(p) => p.read(&path),
            Source::Vpk(v) => v.read(&path),
            Source::Loose(root) => {
                let p = root.join(&path);
                p.is_file().then(|| std::fs::read(p).ok()).flatten()
            }
        })
    }

    /// The sample at 44.1 kHz mono, played at `pitch` (100 normal): played
    /// faster at a higher pitch, so resampled to fewer output samples.
    pub fn pcm(&mut self, sample: &str, pitch: i32) -> Option<&[f32]> {
        let key = (sample.to_string(), pitch);
        if !self.cache.contains_key(&key) {
            let pcm = match self.find(sample) {
                None => {
                    self.missing.push(format!("can't find sound/{sample}; left out"));
                    None
                }
                Some(data) => {
                    let rate = (RATE as f64 * 100.0 / pitch.max(1) as f64).round_ties_even() as u32;
                    decode(&self.ffmpeg, &data, rate)
                }
            };
            self.cache.insert(key.clone(), pcm);
        }
        self.cache[&key].as_deref()
    }

    pub fn loaded(&self) -> usize {
        self.cache.len()
    }
}

/// Any sound file to mono 32-bit floats at `rate`, through ffmpeg.
fn decode(ffmpeg: &Path, data: &[u8], rate: u32) -> Option<Vec<f32>> {
    let mut child = crate::child::command(ffmpeg)
        .args(["-v", "error", "-i", "pipe:0", "-ac", "1", "-ar", &rate.to_string(), "-f", "f32le", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let data = data.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&data));
    let out = child.wait_with_output().ok()?;
    let _ = writer.join();
    if !out.status.success() {
        return None;
    }
    Some(out.stdout.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect())
}

pub struct Step {
    /// The followed run's recorded tick (another runner's steps fall between them).
    pub frame: f64,
    pub sample: String,
    pub volume: f64,
    pub pitch: i32,
}

/// The plugin's steps file: "# ... tickrate T ... start_frame F" header lines,
/// then frame, sample, volume, pitch, level (tab separated): the followed
/// runner's, then in a race the others' (put in order here).
pub fn read_steps(path: &Path) -> Result<(f64, i64, Vec<Step>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut tickrate, mut start) = (None, None);
    let mut steps = vec![];
    for line in text.lines() {
        if line.starts_with('#') {
            let words: Vec<&str> = line.split_whitespace().collect();
            let after = |k: &str| words.iter().position(|w| *w == k).and_then(|i| words.get(i + 1));
            if let Some(t) = after("tickrate") {
                tickrate = t.parse::<f64>().ok();
            }
            if let Some(f) = after("start_frame") {
                start = f.parse::<i64>().ok();
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let bad = || format!("{}: bad line \"{line}\"", path.display());
        if f.len() != 5 {
            return Err(bad());
        }
        steps.push(Step {
            frame: f[0].parse().map_err(|_| bad())?,
            sample: f[1].to_string(),
            volume: f[2].parse().map_err(|_| bad())?,
            pitch: f[3].parse().map_err(|_| bad())?,
        });
    }
    steps.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    match (tickrate, start) {
        (Some(t), Some(s)) => Ok((t, s, steps)),
        _ => Err(format!("{} has no tickrate/start_frame header", path.display())),
    }
}

/// Mixes the steps into `engine_wav`, writing `out`; without `engine_sound`
/// into silence of its length (the steps alone). Returns what it did, for the log.
pub fn mix(
    steps_file: &Path,
    engine_wav: &Path,
    out: &Path,
    sounds: &mut Sounds,
    gain: [f32; 2],
    offset_ms: f64,
    engine_sound: bool,
) -> Result<String, String> {
    let (tickrate, start, steps) = read_steps(steps_file)?;
    let mut audio = wav::read(engine_wav)?;
    if !engine_sound {
        audio.samples.fill(0.0);
    }
    let (ch, frames) = (audio.channels, audio.frames());
    let mut n = 0;
    for st in &steps {
        let at = (((st.frame - start as f64) / tickrate + offset_ms / 1000.0) * RATE as f64).round_ties_even() as i64;
        if at >= frames as i64 {
            break;
        }
        let Some(pcm) = sounds.pcm(&st.sample, st.pitch) else { continue };
        if at < 0 {
            continue;
        }
        let at = at as usize;
        let end = frames.min(at + pcm.len());
        let volume = st.volume as f32;
        for c in 0..ch {
            let g = gain[c.min(1)];
            for (i, &p) in pcm[..end - at].iter().enumerate() {
                audio.samples[(at + i) * ch + c] += p * volume * g;
            }
        }
        n += 1;
    }
    let clipped = wav::write(out, &audio)?;
    let mut msg = format!("mixed in {n} footsteps ({} in the file, {} samples)", steps.len(), sounds.loaded());
    if clipped > 0 {
        msg += &format!("; {clipped} samples clipped");
    }
    Ok(msg)
}

/// For each step, the delay (0-300 ms) and gain that best match a wav with
/// the steps played in the game: how GAIN was measured. Returns a report.
pub fn fit(steps_file: &Path, played_wav: &Path, sounds: &mut Sounds) -> Result<String, String> {
    let (tickrate, start, steps) = read_steps(steps_file)?;
    let audio: Audio = wav::read(played_wav)?;
    let (ch, frames, rate) = (audio.channels, audio.frames(), RATE as usize);
    let mut rows: Vec<(f64, f64, f64, Vec<f64>)> = vec![];
    for st in &steps {
        let t = (st.frame - start as f64) / tickrate;
        let at = (t * rate as f64).round_ties_even() as usize;
        let Some(pcm) = sounds.pcm(&st.sample, st.pitch) else { continue };
        if at + pcm.len() + rate / 3 > frames {
            continue;
        }
        let s: Vec<f64> = pcm[..pcm.len().min(rate / 10)].iter().map(|&x| x as f64).collect();
        let mono: Vec<f64> = (at..at + rate / 3 + s.len())
            .map(|i| (0..ch).map(|c| audio.samples[i * ch + c] as f64).sum::<f64>() / ch as f64)
            .collect();
        let norm = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        let (mut best_c, mut best_lag) = (f64::MIN, 0);
        for lag in (0..rate * 3 / 10).step_by(22) {
            let x = &mono[lag..lag + s.len()];
            let c = dot(x, &s) / (norm(x) * norm(&s) + 1e-12);
            if c > best_c {
                (best_c, best_lag) = (c, lag);
            }
        }
        if best_c < 0.6 {
            continue;
        }
        let gains = (0..ch)
            .map(|c| {
                let x: Vec<f64> =
                    (at + best_lag..at + best_lag + s.len()).map(|i| audio.samples[i * ch + c] as f64).collect();
                dot(&x, &s) / dot(&s, &s) / st.volume
            })
            .collect();
        rows.push((t, best_lag as f64 * 1000.0 / rate as f64, best_c, gains));
    }
    if rows.is_empty() {
        return Err("no footstep matched".into());
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        }
    };
    let lags: Vec<f64> = rows.iter().map(|r| r.1).collect();
    let slope = if rows.len() > 2 {
        let n = rows.len() as f64;
        let mt = rows.iter().map(|r| r.0).sum::<f64>() / n;
        let ml = lags.iter().sum::<f64>() / n;
        let cov: f64 = rows.iter().map(|r| (r.0 - mt) * (r.1 - ml)).sum();
        let var: f64 = rows.iter().map(|r| (r.0 - mt).powi(2)).sum();
        if var > 0.0 {
            cov / var
        } else {
            0.0
        }
    } else {
        0.0
    };
    let gains: Vec<String> = (0..ch).map(|c| format!("{:.3}", median(rows.iter().map(|r| r.3[c]).collect()))).collect();
    let mut out = format!(
        "{} of {} footsteps matched; delay median {:.1} ms (min {:.1}, max {:.1}, trend {:+.2} ms/s); \
         gain per channel (volume 1.0): {}\n",
        rows.len(),
        steps.len(),
        median(lags.clone()),
        lags.iter().copied().fold(f64::MAX, f64::min),
        lags.iter().copied().fold(f64::MIN, f64::max),
        slope,
        gains.join(", ")
    );
    for (t, lag, c, g) in rows.iter().take(12) {
        let g: Vec<String> = g.iter().map(|v| format!("{v:.3}")).collect();
        out += &format!("  {t:7.2} s: {lag:6.1} ms, match {c:.2}, gain {}\n", g.join(" "));
    }
    Ok(out)
}
