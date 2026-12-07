// One render's settings: the defaults (the reference look) and the checks for job files; env.rs reads them from SRL_* variables.

use crate::camera::{Camera, Speed};
use crate::game::video::Detail;
use crate::overlay::{Output, Overlays};
use serde_json::Value;
use std::collections::BTreeMap;

mod env;
mod look;

pub use look::{Look, SNOW_HAZE};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    // The picture.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Game frames per video frame (sdr_sample_mult); 1 = no blur.
    pub blur_samples: u32,
    /// The part of the frame time the shutter is open (sdr_sample_exposure).
    pub exposure: f64,
    pub hud: bool,
    /// r_drawviewmodel: the first-person weapon.
    pub viewmodel: bool,
    /// Extra console commands, after the cfg.
    pub commands: Vec<String>,
    /// How much of the game's detail it draws, for this render only (game::video).
    pub detail: Detail,
    /// The game's MSAA: 0 (off), 2, 4 or 8 samples.
    pub antialias: u32,
    /// Each blended frame drawn shifted by its own fraction of a pixel, within
    /// this many pixels (0 off, 1 like supersampling), so the blur also smooths
    /// edges (the capture layer's `jitter.rs`); needs blur.
    pub blur_antialias: f64,
    /// The shutter's shape: the share of the exposure over which the blended
    /// frames' weights fade in and out (0 all equal; 1 a bell, so streaks fade
    /// out at their ends); needs blur.
    pub shutter_fade: f64,
    /// The game's HDR lighting; maps built without it look the same either way.
    pub hdr: bool,
    /// Bits per colour channel in the video: 8, or 10 (finer steps: no
    /// banding in skies and fog; HEVC only).
    pub bit_depth: u32,
    /// The effects worked out from the game's depth (the capture layer).
    pub look: Look,
    /// Speed, keys and timer over the video (overlay::Overlays), and where they go.
    pub overlays: Overlays,
    pub overlay_output: Output,
    /// Camera keys (chase, orbit) round the followed player; none: the game's own camera.
    pub camera: Camera,
    /// Speed keys (slow motion); none: normal speed.
    pub speed: Speed,
    // The file.
    /// auto/hevc, h264, or an encoder name (game::encoder::ENCODERS).
    pub encoder: String,
    pub audio_delay_ms: f64,
    /// For comparing renders: an MD5 per frame instead of a video.
    pub hash: bool,
    /// With hash: also a lossless copy (<output>.ll.mkv).
    pub lossless: bool,
    // Replays.
    /// A weapon for the bot to hold (silent: attack and reload stay stripped).
    pub weapon: String,
    /// With `weapon`: the bot fires and reloads as recorded (booster maps).
    pub weapon_fire: bool,
    /// On camera keys: the followed player's model (`models/player/....mdl`), "" as recorded.
    pub player_model: String,
    pub steps_in_game: bool,
    /// The game's own sound (the map's music and ambience) under the mixed
    /// footsteps; off: the footsteps and fall damage alone.
    pub map_sound: bool,
    /// Landings fast enough to hurt play the fall-damage sound (servers
    /// without godmode; bhop servers block the damage, so it never played).
    pub fall_damage_sound: bool,
    /// A race: the others' footsteps, as a share of the followed one's volume (0: silent).
    pub ghost_sound: f64,
    /// A race: another runner vanishes once finished, instead of standing on their last frame.
    pub ghost_vanish: bool,
    /// Lines through the world along each runner's path (`trails.rs`); None: none.
    pub trails: Option<crate::trails::Trails>,
    /// A race: how solid the others are drawn, 0-255 (a runner's own `alpha` wins).
    pub ghost_alpha: u8,
    /// A race: what runs made from a demo are lined up on (`race_start.rs`).
    pub race_start: crate::replay::race_start::RaceStart,
    /// The server tick playback starts on.
    pub start_tick: u32,
    /// The movie starts this many server ticks after playback; None: the
    /// ticks nearest `MOVIE_DELAY_S` at the replay's tickrate (3 at 100, 2 at 66).
    pub movie_delay_ticks: Option<u32>,
    // Demos.
    /// Console commands 40 ticks before the start.
    pub demo_commands: Vec<String>,
    // Machinery.
    /// The game-time clock (needed for frame skipping).
    pub clock: bool,
    /// srl_tickrate skips startmovie's own readback.
    pub skip_readback: bool,
    /// The game draws on a second thread while recording (mat_queue_mode 2).
    pub threaded_drawing: bool,
    /// A player's own demo: the camera carried between the demo's ticks every
    /// game frame (clock/srl_clock_smooth.h), so the blur streaks.
    pub smooth_demo_camera: bool,
    /// Linux: cheaper reads from the install (fastfiles/srl_fastfiles.c).
    pub fast_files: bool,
    /// ffmpeg arguments for the layer; overrides encoder and hash.
    pub capture_args: String,
    /// More variables for the game (the layer's other SRL_CAPTURE_*, SRL_CLOCK_TIMING).
    pub env: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 1920,
            height: 1080,
            fps: 60,
            blur_samples: 64,
            exposure: 0.25,
            hud: false,
            viewmodel: false,
            commands: vec![],
            detail: Detail::Maximum,
            antialias: 4,
            blur_antialias: 0.0,
            shutter_fade: 0.0,
            hdr: true,
            bit_depth: 8,
            look: Look::default(),
            overlays: Overlays::default(),
            overlay_output: Output::Video,
            camera: Camera::default(),
            speed: Speed::default(),
            encoder: "auto".into(),
            audio_delay_ms: 0.0,
            hash: false,
            lossless: false,
            weapon: String::new(),
            weapon_fire: false,
            player_model: String::new(),
            steps_in_game: false,
            map_sound: true,
            fall_damage_sound: true,
            ghost_sound: 0.0,
            ghost_vanish: false,
            trails: None,
            ghost_alpha: crate::replay::race::GHOST_ALPHA,
            race_start: Default::default(),
            start_tick: 1200,
            movie_delay_ticks: None,
            demo_commands: vec![],
            clock: true,
            skip_readback: true,
            threaded_drawing: true,
            smooth_demo_camera: true,
            fast_files: true,
            capture_args: String::new(),
            env: BTreeMap::new(),
        }
    }
}

/// `ghost_sound: true`: the others' footsteps at this share of the followed one's volume.
pub const GHOST_SOUND: f64 = 0.4;

/// How long after the server moves the bot the game's picture shows it (`docs/replays.md`, Sync):
/// a tick of interpolation and the engine's own lag, measured at 100 tick (25-29 ms) and 66 tick.
pub const MOVIE_DELAY_S: f64 = 0.028;

impl Settings {
    /// As rendered: with snow or the overcast, a spare game frame per video frame for its
    /// plain frame (`Weather::blur_with_spare`, docs/weather.md).
    pub fn for_render(&self) -> Settings {
        let mut s = self.clone();
        if s.look.weather.lit() && s.clock {
            (s.blur_samples, s.exposure) =
                crate::weather::settings::Weather::blur_with_spare(s.blur_samples, s.exposure);
        }
        s
    }

    /// The ticks the movie starts after playback, at this tickrate.
    pub fn movie_delay_ticks_at(&self, tickrate: f64) -> u32 {
        self.movie_delay_ticks.unwrap_or_else(|| (MOVIE_DELAY_S * tickrate).round() as u32)
    }
}

/// Every setting's name and a line of help (srl-render's help lists them).
pub const SETTINGS: &[(&str, &str)] = &[
    ("width", "video width, 16-7680 (1920)"),
    ("height", "video height, 16-4320 (1080)"),
    ("fps", "video frames per second, 1-1000 (60)"),
    ("blur_samples", "game frames per video frame, 1-1024; 1 = no blur (64)"),
    ("exposure", "part of the frame time the shutter is open, above 0 to 1 (0.25)"),
    ("hud", "show the HUD (false)"),
    ("viewmodel", "show the first-person weapon (false)"),
    ("commands", "extra console commands, a list or one string ([])"),
    ("detail", "the game's detail: maximum, or fast (simple round shadows, about 6% quicker) (maximum)"),
    ("antialias", "smooth edges: 0, 2, 4 or 8 samples (4)"),
    (
        "blur_antialias",
        "smoother edges from the blur, also on fences and leaves: each blended frame shifted within this part of a pixel, 0-1, 0 = off; 1 like supersampling, 0.5 keeps a still camera's textures sharper; needs blur (0)",
    ),
    (
        "shutter_fade",
        "the shutter's shape: streaks fade out at their ends instead of stopping hard; the share of the exposure the blended frames fade in and out over, 0-1, 0 = all equal, 1 a bell; needs blur (0)",
    ),
    ("hdr", "the game's HDR lighting; maps without it look the same either way (true)"),
    ("bit_depth", "bits per colour in the video: 8, or 10 (smooth skies and fog, no banding; HEVC only) (8)"),
    ("overlays", "speed, keys, timer over the video, e.g. {\"speed\": {\"style\": \"gain\"}, \"timer\": {}} ({})"),
    ("overlay_output", "where the overlays go: video, file (<out>.overlay.mov), both (video)"),
    (
        "camera",
        "camera keys round the followed player, eased between, t in seconds of the clip: [{\"t\": 0, \"preset\": \"chase\"}, {\"t\": 3, \"preset\": \"orbit\", \"turns\": 0.25}]; presets chase, orbit; fields distance, height, angle, turns, fov, smooth; Linux, CS:S and TF2 ([]: the game's camera)",
    ),
    (
        "speed",
        "slow motion, eased between keys, t in seconds of the clip: [{\"t\": 2, \"speed\": 1}, {\"t\": 2.5, \"speed\": 0.25}]; 0.05-4; the sound slows with it ([]: normal)",
    ),
    ("encoder", "auto, h264, or an encoder name such as hevc_nvenc or libx264 (auto)"),
    ("audio_delay_ms", "how much later the audio is placed (0)"),
    ("hash", "for comparing renders: an MD5 per frame instead of a video (false)"),
    ("lossless", "with hash: also a lossless copy (false)"),
    ("weapon", "replays: a weapon for the bot to hold, e.g. usp (\"\": a knife)"),
    ("weapon_fire", "replays: with weapon, fire and reload as the player did, for booster maps (false)"),
    ("player_model", "camera keys: the followed player's model, e.g. ct_gign or models/player/....mdl (\"\": as recorded)"),
    ("steps_in_game", "replays: the game plays the footsteps instead of mixing them in (false)"),
    ("fall_damage_sound", "replays: landings fast enough to hurt play the fall-damage sound, as on servers without godmode (true; false: as on bhop servers, which block the damage)"),
    ("map_sound", "replays: the game's own sound, the map's music and ambience, under the footsteps; false: the footsteps and fall damage alone (true)"),
    ("ghost_sound", "a race: the other runners' footsteps, true (0.4 of the followed one's volume) or a share 0-1 (false: silent)"),
    ("ghost_alpha", "a race: how solid the other runners are drawn, 0-255 (100: see-through); a runner's own \"alpha\" wins"),
    ("race_start", "a race: what runs made from a demo are lined up on: {\"zone\": [[x, y, z], [x, y, z]]} (the start zone's corners: where they leave it) or {\"line\": {\"at\": [x, y, z], \"yaw\": degrees}} (where they cross it); null: by place against a shavit run (null)"),
    ("ghost_after_end", "a race: a runner who has finished stands on their last frame (\"stand\") or vanishes (\"vanish\")"),
    (
        "trails",
        "replays: a line through the world along each runner's path, hidden behind walls: true, or {\"colour\": \"runner\"|\"speed\"|\"#rrggbb\", \"behind\": 3|\"all\", \"ahead\": 0|\"all\", \"width\": 3, \"glow\": 0.5, \"fade\": true, \"jumps\": false, \"height\": 24, \"speed_range\": [250, 1000]} (false)",
    ),
    ("start_tick", "replays: the server tick playback starts on, 300-100000 (1200)"),
    ("movie_delay_ticks", "replays: the movie starts this many ticks after playback, 0-1000 (the ticks nearest 28 ms)"),
    ("demo_commands", "demos: console commands just before the start ([])"),
    ("clock", "the game-time clock (true)"),
    ("skip_readback", "skip startmovie's own readback (true)"),
    ("threaded_drawing", "the game draws on a second thread while recording; needs the clock (true)"),
    ("smooth_demo_camera", "player demos: the camera moves every game frame, not once per demo tick, so the blur streaks (true)"),
    ("fast_files", "cheaper reads from the game's install, same files; Linux only (true)"),
    ("capture_args", "ffmpeg arguments for the capture layer, a path with spaces in double quotes; overrides encoder and hash (\"\")"),
    ("env", "more variables for the game ({})"),
];

/// Every setting with its help line, the depth's effects after the game's look.
pub fn all_settings() -> impl Iterator<Item = (&'static str, &'static str)> {
    let at = SETTINGS.iter().position(|(n, _)| *n == "hdr").map_or(SETTINGS.len(), |i| i + 1);
    SETTINGS[..at].iter().chain(look::LOOK_SETTINGS).chain(&SETTINGS[at..]).copied()
}

/// A console command list from a string ("a; b") or a list.
pub fn as_commands(v: &str) -> Vec<String> {
    if v.trim().is_empty() {
        vec![]
    } else {
        vec![v.to_string()]
    }
}

impl Settings {
    /// Sets one setting from a job file's value, checking its type and range.
    /// The error is for people ("\"fps\" must be 1-1000 (got 0)").
    pub fn set(&mut self, key: &str, v: &Value) -> Result<(), String> {
        if let Some(r) = self.look.set(key, v) {
            return r;
        }
        let bad = |what: &str| format!("\"{key}\" should be {what}, not {v}");
        let boolean = || v.as_bool().ok_or_else(|| bad("true or false"));
        let int = |lo: i64, hi: i64| -> Result<i64, String> {
            let n = v.as_i64().ok_or_else(|| bad("a whole number"))?;
            if !(lo..=hi).contains(&n) {
                return Err(format!("\"{key}\" must be {lo}-{hi} (got {n})"));
            }
            Ok(n)
        };
        let number = || v.as_f64().ok_or_else(|| bad("a number"));
        let text = || v.as_str().map(str::to_string).ok_or_else(|| bad("text"));
        let commands = || -> Result<Vec<String>, String> {
            match v {
                Value::String(s) => Ok(as_commands(s)),
                Value::Array(a) => a
                    .iter()
                    .map(|c| c.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()
                    .map(|c| c.into_iter().filter(|c| !c.trim().is_empty()).collect())
                    .ok_or_else(|| bad("a list of commands or one string")),
                _ => Err(bad("a list of commands or one string")),
            }
        };
        match key {
            "width" => self.width = int(16, 7680)? as u32,
            "height" => self.height = int(16, 4320)? as u32,
            "fps" => self.fps = int(1, 1000)? as u32,
            "blur_samples" => self.blur_samples = int(1, 1024)? as u32,
            "exposure" => {
                let e = number()?;
                if !(e > 0.0 && e <= 1.0) {
                    return Err(format!("\"exposure\" must be above 0 and at most 1 (got {e})"));
                }
                self.exposure = e;
            }
            "hud" => self.hud = boolean()?,
            "viewmodel" => self.viewmodel = boolean()?,
            "commands" => self.commands = commands()?,
            "detail" => {
                let d = text()?;
                self.detail = Detail::parse(&d)
                    .ok_or_else(|| format!("\"detail\" must be one of {} (got \"{d}\")", Detail::NAMES.join(", ")))?;
            }
            "hdr" => self.hdr = boolean()?,
            "blur_antialias" => {
                let a = v.as_f64().ok_or_else(|| bad("a number"))?;
                if !(0.0..=1.0).contains(&a) {
                    return Err(format!("\"blur_antialias\" must be 0-1 of a pixel (got {a})"));
                }
                self.blur_antialias = a;
            }
            "shutter_fade" => {
                let f = v.as_f64().ok_or_else(|| bad("a number"))?;
                if !(0.0..=1.0).contains(&f) {
                    return Err(format!("\"shutter_fade\" must be 0-1 (got {f})"));
                }
                self.shutter_fade = f;
            }
            "bit_depth" => {
                let b = v.as_i64().ok_or_else(|| bad("a whole number"))?;
                if b != 8 && b != 10 {
                    return Err(format!("\"bit_depth\" must be 8 or 10 (got {b})"));
                }
                self.bit_depth = b as u32;
            }
            "antialias" => {
                let a = v.as_i64().ok_or_else(|| bad("a whole number"))?;
                if ![0, 2, 4, 8].contains(&a) {
                    return Err(format!("\"antialias\" must be 0 (off), 2, 4 or 8 (got {a})"));
                }
                self.antialias = a as u32;
            }
            "overlays" => self.overlays = Overlays::from_json(v)?,
            "camera" => self.camera = Camera::from_json(v)?,
            "speed" => self.speed = Speed::from_json(v)?,
            "overlay_output" => {
                let o = text()?;
                self.overlay_output = Output::parse(&o).ok_or_else(|| {
                    format!("\"overlay_output\" must be one of {} (got \"{o}\")", Output::NAMES.join(", "))
                })?;
            }
            "encoder" => {
                let e = text()?;
                if !crate::game::encoder::is_choice(&e) {
                    return Err(format!(
                        "unknown encoder \"{e}\" (one of: {})",
                        crate::game::encoder::choices().join(", ")
                    ));
                }
                self.encoder = e;
            }
            "audio_delay_ms" => {
                let d = number()?;
                if d < 0.0 {
                    return Err("\"audio_delay_ms\" can't be negative".into());
                }
                self.audio_delay_ms = d;
            }
            "hash" => self.hash = boolean()?,
            "lossless" => self.lossless = boolean()?,
            "weapon" => self.weapon = text()?,
            "weapon_fire" => self.weapon_fire = boolean()?,
            "player_model" => self.player_model = crate::camera::player_model(&text()?).map_err(|e| bad(&e))?,
            "steps_in_game" => self.steps_in_game = boolean()?,
            "map_sound" => self.map_sound = boolean()?,
            "fall_damage_sound" => self.fall_damage_sound = boolean()?,
            "ghost_sound" => {
                self.ghost_sound = match v {
                    Value::Bool(b) => f64::from(u8::from(*b)) * GHOST_SOUND,
                    Value::Number(n) if n.as_f64().is_some_and(|x| (0.0..=1.0).contains(&x)) => n.as_f64().unwrap(),
                    _ => return Err(bad("true, false or a share 0-1")),
                }
            }
            "ghost_alpha" => self.ghost_alpha = int(0, 255)? as u8,
            "race_start" => self.race_start = crate::replay::race_start::RaceStart::from_json(v)?,
            "ghost_after_end" => {
                self.ghost_vanish = match text()?.as_str() {
                    "stand" => false,
                    "vanish" => true,
                    o => return Err(format!("\"ghost_after_end\" must be \"stand\" or \"vanish\" (got \"{o}\")")),
                }
            }
            "trails" => self.trails = crate::trails::Trails::from_json(v).map_err(|e| e.to_string())?,
            "start_tick" => self.start_tick = int(300, 100000)? as u32,
            "movie_delay_ticks" => self.movie_delay_ticks = Some(int(0, 1000)? as u32),
            "demo_commands" => self.demo_commands = commands()?,
            "clock" => self.clock = boolean()?,
            "skip_readback" => self.skip_readback = boolean()?,
            "threaded_drawing" => self.threaded_drawing = boolean()?,
            "smooth_demo_camera" => self.smooth_demo_camera = boolean()?,
            "fast_files" => self.fast_files = boolean()?,
            "capture_args" => self.capture_args = text()?,
            "env" => {
                let o = v.as_object().ok_or_else(|| bad("an object of variables"))?;
                let mut env = BTreeMap::new();
                for (k, x) in o {
                    let s = match x {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => (if *b { "1" } else { "0" }).to_string(),
                        _ => return Err(format!("\"env\": \"{k}\" should be text or a number")),
                    };
                    env.insert(k.clone(), s);
                }
                self.env = env;
            }
            _ => {
                let names: Vec<&str> =
                    all_settings().map(|(n, _)| n).chain(crate::jobs::file::JOB_KEYS.iter().copied()).collect();
                let close = closest(key, &names);
                return Err(format!("unknown setting \"{key}\"")
                    + &close.map(|c| format!(" (did you mean \"{c}\"?)")).unwrap_or_default());
            }
        }
        Ok(())
    }

    /// Whether this render draws on a second thread. It needs the clock to end
    /// its frames on the main thread (srl_tickrate's SwapBuffers hook).
    pub fn threaded(&self) -> bool {
        self.threaded_drawing && self.clock
    }
}

/// 3840.0 -> "3840", 0.25 -> "0.25" (for console commands and variables).
pub fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// The name in `names` most like `word`, if any is close (difflib's ratio, cutoff 0.6).
fn closest<'a>(word: &str, names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .map(|n| (similarity(word.as_bytes(), n.as_bytes()), *n))
        .filter(|(r, _)| *r >= 0.6)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| n)
}

/// 2 * matching characters / total length, matching by longest common blocks.
fn similarity(a: &[u8], b: &[u8]) -> f64 {
    fn matching(a: &[u8], b: &[u8]) -> usize {
        let (mut best, mut ai, mut bi) = (0, 0, 0);
        for i in 0..a.len() {
            for j in 0..b.len() {
                let mut k = 0;
                while i + k < a.len() && j + k < b.len() && a[i + k] == b[j + k] {
                    k += 1;
                }
                if k > best {
                    (best, ai, bi) = (k, i, j);
                }
            }
        }
        if best == 0 {
            return 0;
        }
        best + matching(&a[..ai], &b[..bi]) + matching(&a[ai + best..], &b[bi + best..])
    }
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    2.0 * matching(a, b) as f64 / (a.len() + b.len()) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn checks_types_ranges_and_typos() {
        let mut s = Settings::default();
        assert!(s.set("fps", &json!(30)).is_ok() && s.fps == 30);
        assert_eq!(s.set("fps", &json!(0)).unwrap_err(), "\"fps\" must be 1-1000 (got 0)");
        assert!(s.set("hud", &json!(1)).is_err());
        assert!(s.set("commands", &json!("cl_drawhud 1")).is_ok() && s.commands == ["cl_drawhud 1"]);
        assert!(s.set("antialias", &json!(3)).is_err());
        assert!(s.set("bit_depth", &json!(10)).is_ok() && s.bit_depth == 10);
        assert!(s.set("blur_antialias", &json!(0.5)).is_ok() && s.blur_antialias == 0.5);
        assert!(s.set("blur_antialias", &json!(2)).is_err());
        assert!(s.set("shutter_fade", &json!(1)).is_ok() && s.shutter_fade == 1.0);
        assert!(s.set("shutter_fade", &json!(-0.1)).is_err());
        assert!(s.set("bit_depth", &json!(12)).is_err());
        assert!(s.set("ambient_occlusion", &json!(2)).is_ok() && s.look.ambient_occlusion == 2.0);
        assert!(s.set("haze_colour", &json!("auto")).is_ok());
        let e = s.set("blur_sample", &json!(3)).unwrap_err();
        assert!(e.contains("did you mean \"blur_samples\""), "{e}");
        assert!(s.set("zzz", &json!(3)).unwrap_err().ends_with("\"zzz\""));
    }

    #[test]
    fn movie_delay_follows_the_tickrate() {
        let mut s = Settings::default();
        assert_eq!((s.movie_delay_ticks_at(100.0), s.movie_delay_ticks_at(66.67)), (3, 2));
        s.set("movie_delay_ticks", &json!(0)).unwrap();
        assert_eq!(s.movie_delay_ticks_at(66.67), 0);
    }

    #[test]
    fn numbers_for_commands() {
        assert_eq!(num(3840.0), "3840");
        assert_eq!(num(0.25), "0.25");
    }
}
