// What the overlays show at each video frame: speed, gain, keys and time, from the replay or the demo's ticks.

use crate::camera::speed::FASTEST;
use crate::camera::Speed;
use crate::demo::header::{commands, views, USERCMD};
use crate::demo::net::Demo;
use crate::demo::players::Players;
use crate::demo::usercmd::UserCmd;
use std::collections::BTreeMap;

// The game's button bits (IN_*).
pub const JUMP: u32 = 1 << 1;
pub const DUCK: u32 = 1 << 2;
pub const FORWARD: u32 = 1 << 3;
pub const BACK: u32 = 1 << 4;
pub const LEFT: u32 = 1 << 9;
pub const RIGHT: u32 = 1 << 10;

/// The speed bar is full at this speed (u/s); the app's preview uses the same.
pub const BAR_FULL: f64 = 2500.0;

/// A move faster than this in one tick is a teleport, not speed.
pub const TELEPORT_SPEED: f64 = 6000.0;

/// What the timer counts.
#[derive(Clone, Debug)]
pub enum Clock {
    /// A replay's run: 0 up to the start tick, the run's time after the end tick.
    Run { start: i64, end: i64, time: f64 },
    /// Time since the clip's first tick.
    Clip,
}

/// The ticks around a clip: positions, buttons (where recorded) and the clock.
#[derive(Clone, Debug)]
pub struct Track {
    pub tickrate: f64,
    /// The tick of pos[0] and buttons[0].
    pub first: i64,
    /// The player's position each tick; None: nobody to follow.
    pub pos: Option<Vec<[f64; 3]>>,
    pub buttons: Option<Vec<u32>>,
    /// The recorded flags each tick (a replay's; FL_ONGROUND 1), where known.
    pub flags: Option<Vec<u32>>,
    pub clock: Clock,
    /// The tick the video starts on.
    pub clip_start: i64,
    /// Speed as the median of three ticks: a demo's camera, unlike a
    /// replay's positions, now and then skips a tick.
    pub smooth: bool,
}

/// What the overlays show at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Values {
    /// Horizontal speed, u/s.
    pub speed: f64,
    /// Speed at the last jump against the jump before (0 until two jumps).
    pub gain: f64,
    pub buttons: u32,
    /// Seconds on the timer.
    pub time: f64,
    /// A race: seconds behind the runner compared against at the same place (negative: ahead); None before the start.
    pub gap: Option<f64>,
}

/// What a render's overlays show: each video frame's values, and what the recording has.
pub struct Shown {
    pub values: Vec<Values>,
    pub has: crate::overlay::draw::Has,
}

impl Shown {
    /// One player's: frame i shows the clip's game time at its video time.
    pub fn of(track: &Track, settings: &crate::settings::Settings, frames: u64) -> Shown {
        let values = if settings.speed.is_on() {
            track.frames_slowed(settings.fps, frames, &settings.speed)
        } else {
            track.frames(settings.fps, frames)
        };
        let has = crate::overlay::draw::Has { keys: track.buttons.is_some(), speed: track.pos.is_some(), gap: false };
        Shown { values, has }
    }
}

/// One player's ticks for the camera, and the tick the clip starts on.
pub fn one_follow(track: Track) -> (Track, f64) {
    let start = track.clip_start as f64;
    (track, start)
}

/// The overlays of one player's ticks, read when the overlays are drawn.
pub fn one_track(
    track: impl FnOnce() -> Result<Track, String>,
) -> impl FnOnce(&crate::settings::Settings, u64) -> Result<Shown, String> {
    move |settings, frames| Ok(Shown::of(&track()?, settings, frames))
}

impl Track {
    /// From a shavit replay (format 12): every recorded tick.
    pub fn from_replay(bytes: &[u8], clip_start: i64) -> Result<Track, String> {
        let bad = || "not a shavit replay in format 12".to_string();
        let magic = b"12:{SHAVITREPLAYFORMAT}{FINAL}\n";
        if !bytes.starts_with(magic) {
            return Err(bad());
        }
        let name_end = magic.len() + bytes[magic.len()..].iter().position(|&c| c == 0).ok_or_else(bad)?;
        let o = name_end + 3; // the map's zero, style, track
        let word = |i: usize| bytes.get(i..i + 4).map(|x| <[u8; 4]>::try_from(x).unwrap()).ok_or_else(bad);
        let int = |i: usize| word(i).map(u32::from_le_bytes);
        let float = |i: usize| word(i).map(f32::from_le_bytes);
        let (pre, run, time, post, rate) = (int(o)?, int(o + 4)?, float(o + 8)?, int(o + 16)?, float(o + 20)?);
        // Then two zone offsets and the time it was written; frames of 10 cells:
        // position x3, angles x2, buttons, flags, move type, mouse, keys.
        let frames_at = o + 36;
        let total = (pre + run + post) as usize;
        let mut pos = Vec::with_capacity(total);
        let mut buttons = Vec::with_capacity(total);
        let mut flags = Vec::with_capacity(total);
        for f in 0..total {
            let at = frames_at + f * 40;
            let (Ok(x), Ok(y), Ok(z), Ok(b), Ok(fl)) =
                (float(at), float(at + 4), float(at + 8), int(at + 20), int(at + 24))
            else {
                break;
            };
            pos.push([x as f64, y as f64, z as f64]);
            buttons.push(b);
            flags.push(fl);
        }
        Ok(Track {
            tickrate: rate as f64,
            first: 0,
            pos: Some(pos),
            buttons: Some(buttons),
            flags: Some(flags),
            clock: Clock::Run { start: pre as i64, end: (pre + run) as i64, time: time as f64 },
            clip_start,
            smooth: false,
        })
    }

    /// From a Momentum replay (.mtv): every recorded tick, the
    /// timer from leaving the start zone to the finish (the last tick).
    pub fn from_mtv(bytes: &[u8], clip_start: i64) -> Result<Track, String> {
        let h = crate::momentum::file::parse(bytes).map_err(|e| e.to_string())?;
        let t = crate::momentum::frames::read(bytes, h.ticks)?;
        let rate = h.tickrate as f64;
        let end = h.ticks as i64 - 1;
        let start = t.timer_start.map_or(end - (h.run_time * rate).round() as i64, |s| s as i64);
        Ok(Track {
            tickrate: rate,
            first: 0,
            pos: Some(t.pos),
            buttons: Some(t.buttons),
            flags: None,
            clock: Clock::Run { start, end, time: h.run_time },
            clip_start,
            smooth: false,
        })
    }

    /// From a demo, ticks start to end. A player's own demo: the recorded
    /// camera and inputs. SourceTV: the followed player's position (entity),
    /// no buttons (not recorded); following nobody: no speed either.
    pub fn from_demo(demo: &Demo, start: i64, end: i64, follow: Option<usize>) -> Result<Track, String> {
        let h = &demo.header;
        let first = start - 100;
        let span = (end + 10 - first) as usize;
        let sourcetv = h.client == "SourceTV Demo";
        let known: BTreeMap<i64, [f64; 3]> = if sourcetv {
            match follow {
                Some(ent) => Players::read(demo, Some(end as i32 + 30), 1000, Some(ent))?
                    .views
                    .into_iter()
                    .map(|(t, o, _, _)| (t as i64, o))
                    .collect(),
                None => BTreeMap::new(),
            }
        } else {
            views(&demo.bytes, h)?.into_iter().map(|(t, (o, _))| (t as i64, o.map(|v| v as f64))).collect()
        };
        let known = without_stalls(known);
        let pos = (!known.is_empty()).then(|| (0..span).map(|i| between(&known, first + i as i64)).collect());
        let buttons = (!sourcetv).then(|| -> Result<Vec<u32>, String> {
            let mut by_tick = BTreeMap::new();
            for c in commands(&demo.bytes, h.demo_protocol)?.into_iter().filter(|c| c.cmd == USERCMD) {
                by_tick.insert(c.tick as i64, UserCmd::read(c.data, h.demo_protocol >= 4).buttons);
            }
            // Each tick holds the last command at or before it.
            Ok((0..span).map(|i| by_tick.range(..=first + i as i64).next_back().map_or(0, |(_, b)| *b)).collect())
        });
        // A recorder who only watched (spectating, e.g. a replay bot) sent no
        // keys: nothing to show rather than keys never pressed.
        let buttons = buttons.transpose()?.filter(|b: &Vec<u32>| b[100..span - 10].iter().any(|&x| x != 0));
        Ok(Track {
            tickrate: 1.0 / demo.tick_interval()?.to_string().parse::<f64>().map_err(|e| e.to_string())?,
            first,
            pos,
            buttons,
            flags: None,
            clock: Clock::Clip,
            clip_start: start,
            smooth: true,
        })
    }

    /// Horizontal speed (u/s) per tick of the track, from tick `first`; a
    /// teleport keeps the speed before it. Empty without positions.
    pub fn speeds(&self) -> Vec<f64> {
        let Some(pos) = &self.pos else { return vec![] };
        let n = pos.len();
        let mut speed = vec![0.0; n];
        for t in 1..n {
            let (a, b) = (pos[t - 1], pos[t]);
            let v = (b[0] - a[0]).hypot(b[1] - a[1]) * self.tickrate;
            speed[t] = if v > TELEPORT_SPEED { speed[t - 1] } else { v };
        }
        if n > 1 {
            speed[0] = speed[1];
        }
        if self.smooth && n > 2 {
            let raw = speed.clone();
            for t in 1..n - 1 {
                let mut w = [raw[t - 1], raw[t], raw[t + 1]];
                w.sort_by(f64::total_cmp);
                speed[t] = w[1];
            }
        }
        speed
    }

    /// Per tick of the track, whether the player jumped on it: upward speed
    /// appearing at once (about 290 u/s). Empty without positions.
    pub(crate) fn jumps(&self) -> Vec<bool> {
        let Some(pos) = &self.pos else { return vec![] };
        let mut jumps = vec![false; pos.len()];
        let mut vz_before = 0.0;
        for t in 1..pos.len() {
            let (a, b) = (pos[t - 1], pos[t]);
            let v = (b[0] - a[0]).hypot(b[1] - a[1]) * self.tickrate;
            let vz = (b[2] - a[2]) * self.tickrate;
            jumps[t] = vz - vz_before > 150.0 && vz > 100.0 && vz < 400.0;
            vz_before = if v > TELEPORT_SPEED { 0.0 } else { vz };
        }
        jumps
    }

    /// Per tick, whether the player jumped on it as the replay plugin plays
    /// the jump (`srl_replay_body.sp`): the first tick off the ground with
    /// jump held, so a walk off a ledge isn't one. Without the recorded
    /// flags, `jumps`.
    pub(crate) fn take_offs(&self) -> Vec<bool> {
        let (Some(flags), Some(buttons)) = (&self.flags, &self.buttons) else { return self.jumps() };
        const IN_JUMP: u32 = 2;
        (0..flags.len())
            .map(|t| {
                t > 0 && flags[t - 1] & 1 != 0 && flags[t] & 1 == 0 && buttons.get(t).is_some_and(|b| b & IN_JUMP != 0)
            })
            .collect()
    }

    /// Each video frame's values: frame i shows tick clip_start + i x tickrate / fps.
    pub fn frames(&self, fps: u32, count: u64) -> Vec<Values> {
        self.values_at((0..count).map(|i| i as f64 * self.tickrate / fps as f64))
    }

    /// Each video frame's values in slow motion: frame i shows the clip's game time at video time i / fps.
    pub fn frames_slowed(&self, fps: u32, count: u64, speed: &Speed) -> Vec<Values> {
        let video_len = count as f64 / fps as f64;
        let tl = speed.timeline(video_len * FASTEST);
        self.values_at((0..count).map(|i| tl.game_at(i as f64 / fps as f64) * self.tickrate))
    }

    /// Speed, gain and buttons per tick of the track, then the values at each
    /// of `ticks` (ticks after clip_start).
    pub(crate) fn values_at(&self, ticks: impl Iterator<Item = f64>) -> Vec<Values> {
        let n = self.pos.as_ref().map_or(0, Vec::len).max(self.buttons.as_ref().map_or(0, Vec::len));
        let mut speed = self.speeds();
        speed.resize(n, 0.0);
        let mut gain = vec![0.0; n];
        if self.pos.is_some() {
            let mut jumps = self.jumps();
            jumps.resize(n, false);
            let (mut last_jump, mut g) = (None::<f64>, 0.0);
            for t in 0..n {
                if jumps[t] {
                    if let Some(j) = last_jump {
                        g = speed[t] - j;
                    }
                    last_jump = Some(speed[t]);
                }
                gain[t] = g;
            }
        }
        ticks
            .map(|after| {
                let tick = self.clip_start as f64 + after;
                let at = tick.floor() as i64;
                let k = (at - self.first).clamp(0, n.saturating_sub(1) as i64) as usize;
                let time = match &self.clock {
                    Clock::Clip => (tick - self.clip_start as f64) / self.tickrate,
                    Clock::Run { start, end, time } => {
                        if at >= *end {
                            *time
                        } else {
                            ((tick - *start as f64) / self.tickrate).max(0.0)
                        }
                    }
                };
                Values {
                    speed: speed.get(k).copied().unwrap_or(0.0),
                    gain: gain.get(k).copied().unwrap_or(0.0),
                    buttons: self.buttons.as_ref().and_then(|b| b.get(k).copied()).unwrap_or(0),
                    time,
                    gap: None,
                }
            })
            .collect()
    }
}

/// A demo's recorded camera sometimes repeats a position for a tick or two
/// and then jumps twice as far (the recorder's frames against the ticks):
/// those repeats are left out, so speed doesn't flicker to 0. Longer runs are
/// the player standing still and stay.
fn without_stalls(known: BTreeMap<i64, [f64; 3]>) -> BTreeMap<i64, [f64; 3]> {
    let all: Vec<(i64, [f64; 3])> = known.into_iter().collect();
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < all.len() {
        let run = all[i..].iter().take_while(|(_, p)| *p == all[i].1).count();
        let keep = if run < 3 { 1 } else { run };
        out.extend(all[i..i + keep].iter().copied());
        i += run;
    }
    out
}

/// The position at `tick`, straight between the known ticks around it.
fn between(known: &BTreeMap<i64, [f64; 3]>, tick: i64) -> [f64; 3] {
    let before = known.range(..=tick).next_back();
    let after = known.range(tick..).next();
    match (before, after) {
        (Some((&t0, a)), Some((&t1, b))) if t1 > t0 => {
            let f = (tick - t0) as f64 / (t1 - t0) as f64;
            [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f)
        }
        (Some((_, a)), _) => *a,
        (None, Some((_, b))) => *b,
        (None, None) => [0.0; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(pos: Vec<[f64; 3]>, clock: Clock) -> Track {
        Track {
            tickrate: 100.0,
            first: 0,
            pos: Some(pos),
            buttons: None,
            flags: None,
            clock,
            clip_start: 0,
            smooth: false,
        }
    }

    #[test]
    fn speed_gain_and_time() {
        // 10 u a tick sideways at 100 tick: 1000 u/s, then a jump, then faster and a jump.
        let mut pos = vec![];
        let (mut x, mut z, mut vz) = (0.0, 0.0, 0.0);
        for t in 0..300 {
            let step = if t < 150 { 10.0 } else { 12.0 };
            x += step;
            if t == 50 || t == 200 {
                vz = 290.0;
            }
            z += vz / 100.0;
            vz -= 8.0;
            if z <= 0.0 {
                (z, vz) = (0.0, 0.0);
            }
            pos.push([x, 0.0, z]);
        }
        let f = track(pos, Clock::Run { start: 100, end: 250, time: 1.5 }).frames(100, 300);
        assert!((f[10].speed - 1000.0).abs() < 1e-6);
        assert!((f[220].speed - 1200.0).abs() < 1e-6);
        assert_eq!(f[100].gain, 0.0);
        assert!((f[220].gain - 200.0).abs() < 1e-6, "{}", f[220].gain);
        assert_eq!((f[50].time, f[150].time, f[299].time), (0.0, 0.5, 1.5));
    }

    #[test]
    fn teleports_keep_the_speed() {
        let pos = vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5000.0, 0.0, 0.0], [5005.0, 0.0, 0.0]];
        let f = track(pos, Clock::Clip).frames(100, 4);
        assert_eq!(f.iter().map(|v| v.speed.round()).collect::<Vec<_>>(), [500.0, 500.0, 500.0, 500.0]);
    }

    #[test]
    fn camera_stalls_left_out() {
        let known: BTreeMap<i64, [f64; 3]> =
            [(0, 0.0), (1, 10.0), (2, 10.0), (3, 30.0), (4, 30.0), (5, 30.0), (6, 30.0)]
                .map(|(t, x)| (t, [x, 0.0, 0.0]))
                .into();
        let kept: Vec<i64> = without_stalls(known).into_keys().collect();
        assert_eq!(kept, [0, 1, 3, 4, 5, 6]);
    }
}
