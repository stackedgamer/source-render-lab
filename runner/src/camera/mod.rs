// Camera and speed paths from a job file (docs/camera.md): the keys, checked once, and the files the clock follows.

mod freeze;
mod glide;
mod json;
pub mod path;
mod place;
pub mod speed;
pub mod whom;

pub use place::{change_hold, key_from_view};
pub use speed::Speed;

/// How a camera key places the camera, relative to the followed player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    /// Behind the player's movement (`angle` moves it round them: 90 their left side), heading smoothed.
    Chase,
    /// Round the player, `turns` a second of video, starting `angle` from behind them at the key's moment.
    Orbit,
    /// The recording's own view (what a render without keys shows); the other fields are unused.
    FirstPerson,
    /// Placed by hand in the live viewfinder; `hold` says how it follows the run.
    Free,
}

impl Preset {
    pub const NAMES: [&str; 4] = ["chase", "orbit", "first_person", "free"];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Chase => "chase",
            Preset::Orbit => "orbit",
            Preset::FirstPerson => "first_person",
            Preset::Free => "free",
        }
    }
}

/// How a `free` key follows the run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    /// Rides with the player: `distance`, `height`, `angle` round them as a chase, `yaw`/`pitch` off aiming at them.
    Player,
    /// Stays at `x y z` in the map and turns to keep the player framed (`yaw`/`pitch` off aiming at them).
    Tripod,
    /// Stays at `x y z` and looks the way `yaw`/`pitch` say.
    Still,
}

impl Hold {
    pub const NAMES: [&str; 3] = ["player", "tripod", "still"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// Placed in the map rather than round the player.
    pub fn in_world(self) -> bool {
        self != Hold::Player
    }
}

/// One camera key. `t`: seconds of the clip's game time (the run's own time, as `start`/`end`).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraKey {
    pub t: f64,
    /// Seconds of video into the freeze at `t` (bullet time; 0 without one).
    pub freeze: f64,
    pub preset: Preset,
    /// From the player's feet, across the floor (units).
    pub distance: f64,
    /// Above the player's feet (units).
    pub height: f64,
    /// Degrees round the player from behind their movement: 90 their left, 180 in front.
    pub angle: f64,
    /// Orbit: turns a second of video, counter-clockwise seen from above (negative: clockwise).
    pub turns: f64,
    /// Field of view, the game's 4:3 degrees (as default_fov).
    pub fov: f64,
    /// Chase (and a free key riding with the player): how many seconds of movement the heading is smoothed over.
    pub smooth: f64,
    /// Free: how it follows the run, and its look and place.
    pub hold: Hold,
    /// Free: degrees off aiming at the player (Player, Tripod), or the direction itself (Still); pitch down positive.
    pub yaw: f64,
    pub pitch: f64,
    /// Free: the picture's tilt, degrees (clockwise positive).
    pub roll: f64,
    /// Free, Tripod and Still: the camera's place in the map.
    pub pos: [f64; 3],
    /// A race: whom the camera follows, by place in the job's `replays` (0, or None: the first, the race's
    /// clock). The app keeps its race list's places here and turns them into the job's on writing it.
    pub follow: Option<usize>,
}

impl CameraKey {
    /// A key of `preset` with the job file's defaults.
    pub fn new(t: f64, preset: Preset) -> CameraKey {
        let orbit = preset == Preset::Orbit;
        CameraKey {
            t,
            freeze: 0.0,
            preset,
            distance: if orbit { 220.0 } else { 160.0 },
            height: if orbit { 90.0 } else { 56.0 },
            angle: 0.0,
            turns: if orbit { 0.15 } else { 0.0 },
            fov: 90.0,
            smooth: 0.5,
            hold: Hold::Player,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            pos: [0.0; 3],
            follow: None,
        }
    }

    /// The runner it follows, by place in the job's `replays`.
    pub fn runner(&self) -> usize {
        self.follow.unwrap_or(0)
    }

    /// A free key placed in the map (a tripod or a still camera).
    pub fn in_world(&self) -> bool {
        self.preset == Preset::Free && self.hold.in_world()
    }
}

/// A clip's keys, rising in time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Camera {
    pub keys: Vec<CameraKey>,
}

/// Where the camera aims: this far above the player's feet.
pub const LOOK_HEIGHT: f64 = 40.0;

impl Camera {
    pub fn is_on(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Whether any key shows the recording's own view.
    pub fn uses_own_view(&self) -> bool {
        self.keys.iter().any(|k| k.preset == Preset::FirstPerson)
    }

    /// Whether any key follows another runner than the race's first (the camera file then says whom, per line).
    pub fn follows_others(&self) -> bool {
        self.keys.iter().any(|k| k.runner() > 0)
    }
}

/// A number rounded to `1/per` (job files stay readable).
pub(crate) fn round(v: f64, per: f64) -> f64 {
    (v * per).round() / per
}

/// A `player_model` setting as the game names the model: "" (as recorded),
/// a stock name (`ct_gign`) or a path under models/player/.
pub fn player_model(name: &str) -> Result<String, String> {
    let name = name.trim().replace('\\', "/");
    let plain = |s: &str| {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./".contains(c)) && !s.contains("..")
    };
    if name.is_empty() {
        Ok(name)
    } else if plain(&name) && !name.contains('/') && !name.contains('.') {
        Ok(format!("models/player/{name}.mdl"))
    } else if plain(&name) && name.starts_with("models/player/") && name.ends_with(".mdl") {
        Ok(name)
    } else {
        Err("\"\", a model name like ct_gign, or a path models/player/....mdl".into())
    }
}

/// The files the clock follows for a render with camera or speed keys
/// (`<out>.camera.txt`, `<out>.speed.txt`) and the variables that point at
/// them, and the followed player's model if one is chosen. `frames`: the video's; `game_len`: the clip's game seconds; `tracks`:
/// the followed player's ticks (a race: each runner's, the job's order, and the tick each is on at the clip's start);
/// `entity`: where the game draws the first (a race's others: the next entities).
pub fn clock_files(
    settings: &crate::settings::Settings,
    stem: &std::path::Path,
    frames: u64,
    game_len: f64,
    tracks: impl FnOnce() -> Result<Vec<(crate::overlay::data::Track, f64)>, String>,
    entity: Option<usize>,
) -> Result<Vec<(String, String)>, String> {
    let speed = &settings.speed;
    let camera = &settings.camera.with_freezes(speed);
    let mut out = vec![];
    if !camera.is_on() && !speed.is_on() {
        return Ok(out);
    }
    let video_len = frames as f64 / settings.fps as f64;
    for k in camera.keys.iter().filter(|k| k.freeze > 0.0) {
        match speed.freeze_at(k.t) {
            Some(f) if k.freeze <= f.length + 1e-6 => {}
            _ => return Err(format!("a camera key at {} s is {} s into a freeze that isn't there", k.t, k.freeze)),
        }
    }
    let timeline = speed.timeline(game_len);
    let file = |suffix: &str| {
        let mut p = stem.as_os_str().to_owned();
        p.push(suffix);
        std::path::PathBuf::from(p)
    };
    let write = |path: &std::path::Path, text: String| {
        std::fs::write(path, text).map_err(|e| format!("writing {}: {e}", path.display()))
    };
    if speed.is_on() {
        let f = file(".speed.txt");
        write(&f, timeline.clock_file(speed, video_len))?;
        out.push(("SRL_CLOCK_SPEED".to_string(), f.display().to_string()));
    }
    if camera.is_on() {
        let entity = entity.ok_or("the camera keys need a player to follow")?;
        let tracks = tracks()?;
        let mut follows = vec![];
        for (track, clip_start) in &tracks {
            let pos = track.pos.as_ref().ok_or("the camera keys need the followed player's positions")?;
            follows.push(path::Follow { pos, first: track.first, clip_start: *clip_start, tickrate: track.tickrate });
        }
        if let Some(k) = camera.keys.iter().map(CameraKey::runner).find(|&k| k >= follows.len()) {
            return Err(format!("a camera key follows runner {}, of {}", k + 1, follows.len()));
        }
        let f = file(".camera.txt");
        write(&f, path::path_file(camera, &timeline, &follows, entity, video_len))?;
        out.push(("SRL_CLOCK_CAMERA".to_string(), f.display().to_string()));
        if !settings.player_model.is_empty() {
            out.push(("SRL_CLOCK_BODY_MODEL".to_string(), settings.player_model.clone()));
        }
    }
    Ok(out)
}

/// Slow motion: the sound, written in game time, stretched to the video's
/// time in place (it plays lower where it's slowed).
pub fn stretch_sound(
    s: &mut crate::session::Session,
    settings: &crate::settings::Settings,
    wav: &std::path::Path,
    frames: u64,
    game_len: f64,
) -> crate::error::Result<()> {
    if !settings.speed.is_on() {
        return Ok(());
    }
    let video_len = frames as f64 / settings.fps as f64;
    settings.speed.timeline(game_len).stretch_wav(wav, wav, video_len).map_err(|e| {
        crate::error::RenderError::new(
            crate::error::Kind::Audio,
            format!("stretching the sound to the slow motion: {e}"),
        )
    })?;
    s.say(format!("sound stretched to the speed keys: {game_len:.2} s of game time over {video_len:.2} s of video"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::player_model;

    #[test]
    fn player_models_as_the_game_names_them() {
        assert_eq!(player_model("").unwrap(), "");
        assert_eq!(player_model("ct_gign").unwrap(), "models/player/ct_gign.mdl");
        assert_eq!(player_model("models/player/custom/x.mdl").unwrap(), "models/player/custom/x.mdl");
        assert_eq!(player_model("models\\player\\t_leet.mdl").unwrap(), "models/player/t_leet.mdl");
        for bad in ["models/weapons/w_knife.mdl", "models/player/../x.mdl", "t_leet; quit", "x.mdl"] {
            assert!(player_model(bad).is_err(), "{bad}");
        }
    }
}
