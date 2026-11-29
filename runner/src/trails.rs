// Path trails (docs/trails.md): the job's `trails` settings and the file of each runner's path the capture layer draws them from (capture/src/trails.rs), with their name tags (name_tags.rs).

use crate::camera::speed::Timeline;
use crate::overlay::data::{Clock, Track, TELEPORT_SPEED};
use crate::replay::race::Lined;
use serde_json::{json, Map, Value};
use std::fmt::Write;

/// What colours a trail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colour {
    /// Each runner's (a race's colours; one replay: white).
    Runner,
    /// By speed, blue at `slow` through green and yellow to red at `fast`.
    Speed,
    Fixed([u8; 3]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trails {
    pub colour: Colour,
    /// Seconds shown behind each runner; None: all of it, from the run's start.
    pub behind: Option<f64>,
    /// Seconds shown ahead (dimmer); None: all of it, to the end.
    pub ahead: Option<f64>,
    /// The line's width, game units.
    pub width: f64,
    /// The halo round it, 0-1.
    pub glow: f64,
    /// Fades out toward its end behind.
    pub fade: bool,
    /// A ring on the ground where each jump left it (the replay's own take-offs).
    pub jumps: bool,
    /// Above the feet, game units.
    pub height: f64,
    /// Colour by speed: blue at or below `slow`, red at or above `fast` (u/s).
    pub slow: f64,
    pub fast: f64,
}

impl Default for Trails {
    fn default() -> Self {
        Trails {
            colour: Colour::Runner,
            behind: Some(3.0),
            ahead: Some(0.0),
            width: 3.0,
            glow: 0.5,
            fade: true,
            jumps: false,
            height: 24.0,
            slow: 250.0,
            fast: 1000.0,
        }
    }
}

const KEYS: &[&str] = &["colour", "behind", "ahead", "width", "glow", "fade", "jumps", "height", "speed_range"];

fn seconds_or_all(v: &Value, key: &str) -> Result<Option<f64>, String> {
    match v {
        Value::String(s) if s == "all" => Ok(None),
        Value::Number(n) if n.as_f64().is_some_and(|x| (0.0..=3600.0).contains(&x)) => Ok(n.as_f64()),
        _ => Err(format!("\"trails\" \"{key}\": seconds 0-3600 or \"all\"")),
    }
}

impl Trails {
    /// `true` (the defaults), `false`/`null` (none) or an object of the fields.
    pub fn from_json(v: &Value) -> Result<Option<Trails>, String> {
        let o = match v {
            Value::Bool(false) | Value::Null => return Ok(None),
            Value::Bool(true) => return Ok(Some(Trails::default())),
            Value::Object(o) => o,
            _ => return Err("\"trails\": true, false or {\"colour\": ..., \"behind\": ...}".into()),
        };
        let mut t = Trails::default();
        for (k, v) in o {
            let num = |lo: f64, hi: f64| {
                v.as_f64()
                    .filter(|x| (lo..=hi).contains(x))
                    .ok_or_else(|| format!("\"trails\" \"{k}\": a number {lo}-{hi}"))
            };
            let boolean = || v.as_bool().ok_or_else(|| format!("\"trails\" \"{k}\": true or false"));
            match k.as_str() {
                "colour" => {
                    t.colour = match v.as_str() {
                        Some("runner") => Colour::Runner,
                        Some("speed") => Colour::Speed,
                        Some(s) => Colour::Fixed(crate::replay::race::parse_colour(s).ok_or_else(|| {
                            format!("\"trails\" \"colour\": \"runner\", \"speed\" or \"#rrggbb\" (got \"{s}\")")
                        })?),
                        None => return Err("\"trails\" \"colour\": \"runner\", \"speed\" or \"#rrggbb\"".into()),
                    }
                }
                "behind" => t.behind = seconds_or_all(v, k)?,
                "ahead" => t.ahead = seconds_or_all(v, k)?,
                "width" => t.width = num(0.5, 64.0)?,
                "glow" => t.glow = num(0.0, 1.0)?,
                "fade" => t.fade = boolean()?,
                "jumps" => t.jumps = boolean()?,
                "height" => t.height = num(-16.0, 96.0)?,
                "speed_range" => {
                    let r: Vec<f64> =
                        v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                    match r[..] {
                        [a, b] if (0.0..b).contains(&a) && b <= 10000.0 => (t.slow, t.fast) = (a, b),
                        _ => return Err("\"trails\" \"speed_range\": [slow, fast] in u/s, slow below fast".into()),
                    }
                }
                _ => return Err(format!("\"trails\": unknown field \"{k}\" (fields: {})", KEYS.join(", "))),
            }
        }
        Ok(Some(t))
    }

    /// The job file's words for these trails: only what differs from the defaults.
    pub fn to_json(&self) -> Value {
        let d = Trails::default();
        let mut o = Map::new();
        let secs = |v: Option<f64>| v.map_or(json!("all"), |s| json!(s));
        if self.colour != d.colour {
            o.insert(
                "colour".into(),
                match self.colour {
                    Colour::Runner => json!("runner"),
                    Colour::Speed => json!("speed"),
                    Colour::Fixed([r, g, b]) => json!(format!("#{r:02x}{g:02x}{b:02x}")),
                },
            );
        }
        if self.behind != d.behind {
            o.insert("behind".into(), secs(self.behind));
        }
        if self.ahead != d.ahead {
            o.insert("ahead".into(), secs(self.ahead));
        }
        for (k, v, dv) in
            [("width", self.width, d.width), ("glow", self.glow, d.glow), ("height", self.height, d.height)]
        {
            if v != dv {
                o.insert(k.into(), json!(v));
            }
        }
        for (k, v, dv) in [("fade", self.fade, d.fade), ("jumps", self.jumps, d.jumps)] {
            if v != dv {
                o.insert(k.into(), json!(v));
            }
        }
        if (self.slow, self.fast) != (d.slow, d.fast) {
            o.insert("speed_range".into(), json!([self.slow, self.fast]));
        }
        if o.is_empty() {
            json!(true)
        } else {
            Value::Object(o)
        }
    }
}

/// The trails file's game times are this far apart in video time.
const EVERY: f64 = 0.005;

/// The layer's file: how they look, the clip's game time every 5 ms of video,
/// then per runner its tickrate, its point index when the video starts, its
/// colour, its points from where it can first be shown to where it last can
/// (`x y z speed` at the trail's height; a negative speed: a teleport ends
/// there) and its jumps (`jump x y z point speed`, the feet where it left the
/// ground), then its name tag (`name_tags::write`). `tracks`: each runner's
/// ticks and its tick at the clip's start (`race::tracks`); `colours`: each
/// runner's; `starts`: the recorded tick each runner starts on (a race's
/// line-up; None: its timer's start). No line is drawn before it (where they
/// spawned or teleported in to start: its points there get a negative speed,
/// so no segment reaches them), though the points are there for a tag. No
/// trails (`t` None, flag 8): the points only for the tags.
#[allow(clippy::too_many_arguments)]
pub fn file(
    t: Option<&Trails>,
    tags: &[Option<crate::name_tags::Tag>],
    tracks: &[(Track, f64)],
    colours: &[[u8; 3]],
    starts: &[Option<f64>],
    timeline: &Timeline,
    game_len: f64,
    video_len: f64,
) -> String {
    let tags_only = Trails { behind: Some(0.0), ahead: Some(0.0), jumps: false, ..Trails::default() };
    let t = t.unwrap_or(&tags_only);
    let lines = !std::ptr::eq(t, &tags_only);
    let mut out = String::from("srl trails 1\n");
    let flags = u32::from(t.fade) | if t.colour == Colour::Speed { 2 } else { 0 } | if lines { 0 } else { 8 };
    let ring = if t.jumps { 14.0 + t.width } else { 0.0 };
    let _ = writeln!(
        out,
        "look {} {} {} {} {flags} {} {} {ring}",
        t.width / 2.0,
        t.glow,
        t.behind.unwrap_or(1e9),
        t.ahead.unwrap_or(1e9),
        t.slow,
        t.fast
    );
    let steps = (video_len / EVERY).ceil() as usize + 2;
    let times: Vec<String> = (0..steps).map(|i| format!("{:.5}", timeline.game_at(i as f64 * EVERY))).collect();
    let _ = writeln!(out, "times {EVERY} {}", times.join(" "));
    for (k, (track, clip_start)) in tracks.iter().enumerate() {
        let Some(pos) = &track.pos else { continue };
        if pos.len() < 2 {
            continue;
        }
        let rate = track.tickrate;
        let at = clip_start - track.first as f64;
        let run_start = match (starts.get(k).copied().flatten(), &track.clock) {
            (Some(tick), _) => (tick - track.first as f64).max(0.0).floor(),
            (None, Clock::Run { start, .. }) => (start - track.first).max(0) as f64,
            _ => 0.0,
        };
        let lo = match t.behind {
            Some(s) => (at - s * rate - 2.0).floor(),
            None => run_start.min(at.floor()),
        }
        .max(0.0) as usize;
        let hi = match t.ahead {
            Some(s) => ((at + (game_len + s) * rate + 2.0).ceil() as usize).min(pos.len()),
            None => pos.len(),
        }
        .max(lo + 2)
        .min(pos.len());
        let colour = match t.colour {
            Colour::Fixed(c) => c,
            _ => colours.get(k).copied().unwrap_or([255, 255, 255]),
        };
        let _ = writeln!(out, "runner {rate} {} {} {} {}", at - lo as f64, colour[0], colour[1], colour[2]);
        let speeds = track.speeds();
        for i in lo..hi {
            let p = pos[i];
            let cut = i as f64 <= run_start
                || i > 0 && (p[0] - pos[i - 1][0]).hypot(p[1] - pos[i - 1][1]) * rate > TELEPORT_SPEED;
            // At least 0.1, so a cut written to one decimal stays negative ("-0.0" reads as no cut).
            let s = speeds[i].max(0.1);
            let _ = writeln!(out, "{:.2} {:.2} {:.2} {:.1}", p[0], p[1], p[2] + t.height, if cut { -s } else { s });
        }
        if t.jumps {
            for (i, _) in track
                .take_offs()
                .iter()
                .enumerate()
                .filter(|(i, j)| **j && (lo + 1..hi).contains(i) && *i as f64 > run_start)
            {
                let p = pos[i - 1];
                let _ = writeln!(out, "jump {:.2} {:.2} {:.2} {} {:.1}", p[0], p[1], p[2], i - lo, speeds[i]);
            }
        }
        if let Some(Some(tag)) = tags.get(k) {
            crate::name_tags::write(&mut out, tag, crate::name_tags::ABOVE_FEET - t.height);
        }
    }
    out
}

/// Each runner's colour (one replay, `race` empty: white).
pub fn colours(race: &[Lined]) -> Vec<[u8; 3]> {
    if race.is_empty() {
        vec![[255; 3]]
    } else {
        race.iter().map(|r| r.colour).collect()
    }
}

/// Where each runner's trail may start: a race's line-up (where its timer starts), one replay's own timer (None).
pub fn starts(race: &[Lined]) -> Vec<Option<f64>> {
    if race.is_empty() {
        vec![None]
    } else {
        race.iter().map(|r| Some(r.timer)).collect()
    }
}

/// Writes `<out>.trails.txt` for a render with trails or name tags (`race`:
/// its runners; empty for one replay) and returns the variables that point the
/// layer at it (and have the clock tell it each frame's camera); nothing without.
pub fn files(
    settings: &crate::settings::Settings,
    stem: &std::path::Path,
    frames: u64,
    game_len: f64,
    tracks: impl FnOnce() -> Result<Vec<(Track, f64)>, String>,
    race: &[Lined],
) -> Result<Vec<(String, String)>, String> {
    let st = settings.overlays.tags.as_ref().filter(|_| race.len() > 1);
    if settings.trails.is_none() && st.is_none() {
        return Ok(vec![]);
    }
    let tracks = tracks()?;
    let tags = crate::name_tags::for_race(st, race, &tracks, game_len, settings.width, settings.height)?;
    if settings.trails.is_none() && tags.is_empty() {
        return Ok(vec![]);
    }
    let video_len = frames as f64 / settings.fps as f64;
    let timeline = settings.speed.timeline(game_len);
    let (colours, starts) = (colours(race), starts(race));
    let text = file(settings.trails.as_ref(), &tags, &tracks, &colours, &starts, &timeline, game_len, video_len);
    let mut path = stem.as_os_str().to_owned();
    path.push(".trails.txt");
    let path = std::path::PathBuf::from(path);
    std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(vec![
        ("SRL_CAPTURE_TRAILS".to_string(), path.display().to_string()),
        ("SRL_CLOCK_FOV".to_string(), "1".to_string()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Speed;

    fn track(n: usize) -> Track {
        let mut pos: Vec<[f64; 3]> = (0..n).map(|i| [i as f64 * 5.0, 0.0, 0.0]).collect();
        // A jump at tick 20, a teleport at 30.
        for (i, p) in pos.iter_mut().enumerate().skip(20) {
            p[2] = (i - 19) as f64 * 2.9 - (i - 19) as f64 * (i - 19) as f64 * 0.04;
        }
        for p in pos.iter_mut().skip(30) {
            p[0] += 5000.0;
        }
        Track {
            tickrate: 100.0,
            first: 0,
            pos: Some(pos),
            buttons: None,
            take_offs: None,
            clock: Clock::Run { start: 10, end: 60, time: 0.5 },
            clip_start: 15,
            smooth: false,
        }
    }

    #[test]
    fn settings_round_trip_and_checks() {
        assert_eq!(Trails::from_json(&json!(false)).unwrap(), None);
        assert_eq!(Trails::from_json(&json!(true)).unwrap(), Some(Trails::default()));
        let t = Trails::from_json(
            &json!({"colour": "speed", "behind": "all", "ahead": 1, "jumps": true, "speed_range": [300, 900]}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (t.colour, t.behind, t.ahead, t.jumps, t.slow, t.fast),
            (Colour::Speed, None, Some(1.0), true, 300.0, 900.0)
        );
        assert_eq!(Trails::from_json(&t.to_json()).unwrap(), Some(t));
        assert_eq!(Trails::default().to_json(), json!(true));
        let red = Trails::from_json(&json!({"colour": "#ff0000"})).unwrap().unwrap();
        assert_eq!(red.colour, Colour::Fixed([255, 0, 0]));
        for bad in [json!({"colour": "pink"}), json!({"width": 0}), json!({"behind": -1}), json!({"wide": 3}), json!(3)]
        {
            assert!(Trails::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_file_has_the_shown_points_jumps_and_teleports() {
        let t = Trails { behind: Some(0.03), jumps: true, ..Trails::default() };
        let tl = Speed::default().timeline(0.2);
        let f = file(Some(&t), &[], &[(track(100), 16.5)], &[[255, 0, 0]], &[None], &tl, 0.2, 0.2);
        let lines: Vec<&str> = f.lines().collect();
        assert_eq!(lines[0], "srl trails 1");
        assert!(lines[1].starts_with("look 1.5 0.5 0.03 0 1 "));
        assert!(lines[2].starts_with("times 0.005 0.00000 0.00500"));
        // From 0.03 s (3 ticks) and 2 more before tick 16.5, to the clip's end.
        assert_eq!(lines[3], "runner 100 5.5 255 0 0");
        assert!(lines[4].starts_with("55.00 0.00 24.00"));
        assert!(f.lines().any(|l| l.starts_with("jump 95.00 0.00 0.00 9 ")));
        assert!(f.lines().any(|l| l.starts_with("5150.00 0.00") && l.ends_with(" -500.0")), "{f}");
        let all = Trails { behind: None, ..Trails::default() };
        let f = file(Some(&all), &[], &[(track(100), 15.5)], &[[1, 2, 3]], &[None], &tl, 0.2, 0.2);
        assert!(f.lines().any(|l| l == "runner 100 5.5 1 2 3"), "from the timer's start");
    }

    #[test]
    fn nothing_drawn_before_the_runner_starts() {
        // Seconds behind reaching back before the timer's start (tick 10): its points are there (for a tag), with
        // a negative speed up to and with the start, so no segment reaches them.
        let t = Trails { behind: Some(1.0), ..Trails::default() };
        let tl = Speed::default().timeline(0.2);
        let speeds = |f: &str| -> Vec<f64> {
            f.lines()
                .skip(4)
                .take_while(|l| !l.starts_with("jump"))
                .map(|l| l.split(' ').nth(3).unwrap().parse().unwrap())
                .collect()
        };
        let f = file(Some(&t), &[], &[(track(100), 15.5)], &[[1, 2, 3]], &[None], &tl, 0.2, 0.2);
        assert!(f.lines().any(|l| l == "runner 100 15.5 1 2 3"), "{f}");
        let s = speeds(&f);
        assert!(s[..=10].iter().all(|v| *v < 0.0) && s[11] > 0.0, "{s:?}");
        // A race's start (tick 13.2) instead; no jump marker before it either.
        let f = file(Some(&t), &[], &[(track(100), 15.5)], &[[1, 2, 3]], &[Some(13.2)], &tl, 0.2, 0.2);
        let s = speeds(&f);
        assert!(s[..=13].iter().all(|v| *v < 0.0) && s[14] > 0.0, "{s:?}");
        let f = file(Some(&t), &[], &[(track(100), 15.5)], &[[1, 2, 3]], &[Some(25.0)], &tl, 0.2, 0.2);
        assert!(!f.contains("jump "), "the jump at tick 20 is before the start");
        // Standing still before the start: still cut ("-0.0" would read as not).
        let mut still = track(100);
        if let Some(p) = still.pos.as_mut() {
            for q in p.iter_mut().take(12) {
                *q = [55.0, 0.0, 0.0];
            }
        }
        let f = file(Some(&t), &[], &[(still, 15.5)], &[[1, 2, 3]], &[None], &tl, 0.2, 0.2);
        let s = speeds(&f);
        assert!(s[..=10].iter().all(|v| *v < 0.0), "{s:?}");
    }

    #[test]
    fn tags_without_trails() {
        let tl = Speed::default().timeline(0.2);
        let tag = crate::name_tags::Tag {
            w: 2,
            h: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 0, 0],
            by_place: vec![],
            places: vec![],
        };
        let f = file(None, &[Some(tag)], &[(track(100), 15.5)], &[[1, 2, 3]], &[None], &tl, 0.2, 0.2);
        // No line (flag 8), the points round the clip for the tag, and the tag 84 units over the feet.
        let flags: u32 = f.lines().nth(1).unwrap().split(' ').nth(5).unwrap().parse().unwrap();
        assert!(flags & 8 != 0, "{f}");
        assert!(f.contains("tag 2 1 60.00\npx ff0000ff00000000\n"), "{f}");
    }
}
