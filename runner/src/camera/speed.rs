// Slow motion and freezes: the speed keys, the clip's game time against video time, the clock's speed file and the sound stretched to the video.

use crate::replay::steps::wav::{self, Audio, RATE};
use serde_json::Value;
use std::path::Path;

/// One speed key: from `t` (seconds of the clip's game time) on, `speed` game seconds per video second.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeedKey {
    pub t: f64,
    pub speed: f64,
}

/// A freeze (bullet time): the game held still at `t` (the clip's game
/// seconds) for `length` seconds of video, while the camera keeps moving.
#[derive(Clone, Debug, PartialEq)]
pub struct Freeze {
    pub t: f64,
    pub length: f64,
    /// Degrees the camera goes round the held player (`camera/freeze.rs`); None: the shots' camera, held.
    pub orbit: Option<f64>,
}

/// A clip's speed keys, rising in time; eased (smoothstep) between keys, held
/// outside them; and its freezes, rising in time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speed {
    pub keys: Vec<SpeedKey>,
    pub freezes: Vec<Freeze>,
}

/// The clock's limits (clock/srl_clock_speed.h).
pub const SLOWEST: f64 = 0.05;
pub const FASTEST: f64 = 4.0;
/// A freeze's longest stretch of video (s).
pub const LONGEST_FREEZE: f64 = 30.0;
/// The clock's speed in a freeze: never 0 (it divides by it); over 30 s of
/// video the game moves 3 ms, under a third of a tick at 100 tick.
pub const FROZEN: f64 = 0.0001;

/// Game time between the timeline's entries (s).
const STEP: f64 = 0.0005;

/// smoothstep: 0 to 1, starting and ending gently.
pub fn ease(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

impl Speed {
    /// Whether the speed ever changes from normal.
    pub fn is_on(&self) -> bool {
        self.keys.iter().any(|k| k.speed != 1.0) || !self.freezes.is_empty()
    }

    /// The freeze held at game time `t`, if any (a key or camera key there belongs to it).
    pub fn freeze_at(&self, t: f64) -> Option<&Freeze> {
        self.freezes.iter().find(|f| (f.t - t).abs() < 1e-6)
    }

    /// From a job file: `[{"t": 0, "speed": 1}, {"t": 1.5, "speed": 0.25}, {"t": 2, "freeze": 3}, ...]`
    /// (a freeze: `freeze` seconds of video held at `t`).
    pub fn from_json(v: &Value) -> Result<Speed, String> {
        let list = v.as_array().ok_or("\"speed\" should be a list of keys, e.g. [{\"t\": 1, \"speed\": 0.25}]")?;
        let mut keys: Vec<SpeedKey> = vec![];
        let mut freezes: Vec<Freeze> = vec![];
        for (i, k) in list.iter().enumerate() {
            let at = format!("speed key {}", i + 1);
            let o = k.as_object().ok_or_else(|| format!("{at} should be an object"))?;
            let num = |name: &str| o.get(name).and_then(Value::as_f64).ok_or_else(|| format!("{at} needs \"{name}\""));
            let fields: &[&str] = if o.contains_key("freeze") { &["t", "freeze", "orbit"] } else { &["t", "speed"] };
            if let Some(n) = o.keys().find(|n| !fields.contains(&n.as_str()) && !n.starts_with('_')) {
                return Err(format!("{at}: unknown field \"{n}\" ({})", fields.join(", ")));
            }
            if o.contains_key("freeze") {
                let (t, length) = (num("t")?, num("freeze")?);
                if !(0.1..=LONGEST_FREEZE).contains(&length) {
                    return Err(format!("{at}: \"freeze\" must be 0.1-{LONGEST_FREEZE} seconds (got {length})"));
                }
                if t < 0.0 || freezes.last().is_some_and(|l| t <= l.t) {
                    return Err(format!(
                        "{at}: a freeze's \"t\" must be 0 or more and after the freeze before (got {t})"
                    ));
                }
                let orbit = match o.get("orbit") {
                    None => None,
                    Some(v) => match v.as_f64() {
                        Some(d) if (-3600.0..=3600.0).contains(&d) => Some(d),
                        _ => return Err(format!("{at}: \"orbit\" must be degrees, -3600 to 3600 (got {v})")),
                    },
                };
                freezes.push(Freeze { t, length, orbit });
                continue;
            }
            let (t, speed) = (num("t")?, num("speed")?);
            if !(SLOWEST..=FASTEST).contains(&speed) {
                return Err(format!("{at}: \"speed\" must be {SLOWEST}-{FASTEST} (got {speed})"));
            }
            if t < 0.0 || keys.last().is_some_and(|l| t <= l.t) {
                return Err(format!("{at}: \"t\" must be 0 or more and after the key before (got {t})"));
            }
            keys.push(SpeedKey { t, speed });
        }
        Ok(Speed { keys, freezes })
    }

    /// As a job file has them.
    pub fn to_json(&self) -> Value {
        let keys = self
            .keys
            .iter()
            .map(|k| serde_json::json!({"t": super::round(k.t, 1000.0), "speed": super::round(k.speed, 1000.0)}));
        let freezes = self.freezes.iter().map(|f| {
            let mut o = serde_json::json!({"t": super::round(f.t, 1000.0), "freeze": super::round(f.length, 1000.0)});
            if let Some(d) = f.orbit {
                o["orbit"] = super::round(d, 1000.0).into();
            }
            o
        });
        Value::Array(keys.chain(freezes).collect())
    }

    /// The speed at game time g of the clip.
    pub fn at(&self, g: f64) -> f64 {
        let Some(first) = self.keys.first() else { return 1.0 };
        let i = self.keys.partition_point(|k| k.t <= g);
        if i == 0 {
            return first.speed;
        }
        let a = &self.keys[i - 1];
        match self.keys.get(i) {
            None => a.speed,
            Some(b) => a.speed + (b.speed - a.speed) * ease((g - a.t) / (b.t - a.t)),
        }
    }

    /// Video time against game time over a clip of `game_len` seconds (and a little past it).
    pub fn timeline(&self, game_len: f64) -> Timeline {
        let n = (game_len / STEP).ceil() as usize + 2000;
        let mut video = Vec::with_capacity(n + 1);
        let mut v = 0.0;
        video.push(v);
        for i in 0..n {
            let (g0, g1) = (i as f64 * STEP, (i + 1) as f64 * STEP);
            v += STEP * 0.5 * (1.0 / self.at(g0) + 1.0 / self.at(g1));
            video.push(v);
        }
        let mut tl = Timeline { video, last_speed: self.at(n as f64 * STEP), freezes: vec![] };
        tl.freezes = self.freezes.iter().map(|f| (f.t, tl.base_video_at(f.t), f.length)).collect();
        tl
    }

    /// Video frames for a clip that runs `frames` at normal speed.
    pub fn frames(&self, frames: u64, fps: u32) -> u64 {
        if !self.is_on() {
            return frames;
        }
        let game_len = frames as f64 / fps as f64;
        (self.timeline(game_len).video_at(game_len) * fps as f64).round().max(1.0) as u64
    }
}

/// Video time at each STEP of game time from the clip's start, without the
/// freezes; and the freezes: game time, video time without freezes, length.
pub struct Timeline {
    video: Vec<f64>,
    last_speed: f64,
    freezes: Vec<(f64, f64, f64)>,
}

impl Timeline {
    /// Video time at game time `g`; at a freeze's own moment, the freeze's start.
    pub fn video_at(&self, g: f64) -> f64 {
        self.base_video_at(g) + self.freezes.iter().filter(|f| g > f.0 + 1e-6).map(|f| f.2).sum::<f64>()
    }

    /// Game time at video time `v`: a freeze's moment all through it.
    pub fn game_at(&self, v: f64) -> f64 {
        let mut before = 0.0;
        for &(t, start, len) in &self.freezes {
            let start = start + before;
            if v < start {
                break;
            }
            if v <= start + len {
                return t;
            }
            before += len;
        }
        self.base_game_at(v - before)
    }

    /// Whether video time `v` is inside a freeze.
    pub fn frozen(&self, v: f64) -> bool {
        let mut before = 0.0;
        for &(_, start, len) in &self.freezes {
            if v >= start + before && v <= start + before + len {
                return true;
            }
            before += len;
        }
        false
    }

    fn base_video_at(&self, g: f64) -> f64 {
        let x = (g / STEP).max(0.0);
        let i = x.floor() as usize;
        match (self.video.get(i), self.video.get(i + 1)) {
            (Some(a), Some(b)) => a + (b - a) * (x - i as f64),
            _ => self.video[self.video.len() - 1] + (g - (self.video.len() - 1) as f64 * STEP) / self.last_speed,
        }
    }

    fn base_game_at(&self, v: f64) -> f64 {
        let i = self.video.partition_point(|&x| x <= v);
        if i == 0 {
            return 0.0;
        }
        if i >= self.video.len() {
            let n = self.video.len() - 1;
            return n as f64 * STEP + (v - self.video[n]) * self.last_speed;
        }
        let (a, b) = (self.video[i - 1], self.video[i]);
        ((i - 1) as f64 + (v - a) / (b - a)) * STEP
    }

    /// The clock's speed file (`t speed`, t in video seconds; clock/srl_clock_speed.h): every 5 ms of video.
    pub fn clock_file(&self, speed: &Speed, video_len: f64) -> String {
        let mut out = String::from("# Source Render Lab speed path: video seconds, game seconds per video second\n");
        let n = ((video_len + 0.5) / 0.005).ceil() as usize;
        for i in 0..=n {
            let v = i as f64 * 0.005;
            let s = if self.frozen(v) { FROZEN } else { speed.at(self.game_at(v)) };
            out += &format!("{v:.4} {s:.6}\n");
        }
        out
    }

    /// The game's sound (game time from the recording's first frame) stretched to video time, `video_len`
    /// seconds: slowed sound plays lower, like tape.
    pub fn stretch_wav(&self, from: &Path, to: &Path, video_len: f64) -> Result<(), String> {
        let a = wav::read(from)?;
        let ch = a.channels;
        let n_in = a.frames();
        let n_out = (video_len * RATE as f64).round() as usize;
        let mut samples = vec![0.0f32; n_out * ch];
        for j in 0..n_out {
            // A freeze is silent.
            if self.frozen(j as f64 / RATE as f64) {
                continue;
            }
            let x = self.game_at(j as f64 / RATE as f64) * RATE as f64;
            let i = x.floor() as usize;
            if i + 1 >= n_in {
                break;
            }
            let f = (x - i as f64) as f32;
            for c in 0..ch {
                let (p, q) = (a.samples[i * ch + c], a.samples[(i + 1) * ch + c]);
                samples[j * ch + c] = p + (q - p) * f;
            }
        }
        wav::write(to, &Audio { channels: ch, samples }).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quarter_speed_takes_four_times_the_video() {
        let s = Speed::from_json(&json!([{"t": 0, "speed": 0.25}])).unwrap();
        assert!(s.is_on());
        assert_eq!(s.frames(120, 60), 480);
        let tl = s.timeline(2.0);
        assert!((tl.video_at(1.0) - 4.0).abs() < 1e-9);
        assert!((tl.game_at(6.0) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn eased_between_keys_and_normal_without_keys() {
        let s = Speed::from_json(&json!([{"t": 1, "speed": 1}, {"t": 2, "speed": 0.5}])).unwrap();
        assert_eq!((s.at(0.0), s.at(1.5), s.at(3.0)), (1.0, 0.75, 0.5));
        assert!(!Speed::default().is_on());
        assert_eq!(Speed::default().frames(77, 60), 77);
        // 1 s normal, 1 s easing (on average 1/0.75-ish), then 1 s at half: about 1 + 1.4 + 2.
        let tl = s.timeline(3.0);
        assert!((tl.video_at(3.0) - 4.4).abs() < 0.05, "{}", tl.video_at(3.0));
        assert!((tl.game_at(tl.video_at(2.3)) - 2.3).abs() < 1e-6);
        assert!(Speed::from_json(&json!([{"t": 0, "speed": 0}])).is_err());
        assert!(Speed::from_json(&json!([{"t": 1, "speed": 1}, {"t": 0.5, "speed": 1}])).is_err());
    }

    #[test]
    fn a_freeze_holds_the_game_for_its_length() {
        let s = Speed::from_json(&json!([{"t": 1, "freeze": 2, "orbit": 180}])).unwrap();
        assert!(s.is_on() && s.freeze_at(1.0).is_some());
        assert_eq!(s.frames(120, 60), 240);
        let tl = s.timeline(2.0);
        assert!((tl.video_at(1.0) - 1.0).abs() < 1e-9, "the freeze's moment is its start");
        assert!((tl.video_at(1.5) - 3.5).abs() < 1e-9);
        assert_eq!((tl.game_at(1.2), tl.game_at(2.9)), (1.0, 1.0));
        assert!((tl.game_at(3.5) - 1.5).abs() < 1e-9);
        assert!(tl.frozen(2.0) && !tl.frozen(3.5));
        assert!(tl.clock_file(&s, 4.0).contains("2.0000 0.000100"));
        assert_eq!(Speed::from_json(&s.to_json()).unwrap(), s);
        assert!(Speed::from_json(&json!([{"t": 1, "freeze": 0}])).is_err());
    }
}
