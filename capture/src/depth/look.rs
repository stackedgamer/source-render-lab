// The effects worked out from the game's depth, all optional (off by default): ambient occlusion, depth of field, distance haze, light shafts, bounced light, motion blur's gap fill, weather; their settings (params.rs packs them for depth.wgsl). The picture's colour (tone.rs) is read with them, so the viewfinder's file carries it too.

use super::open_sky::OPEN_SKY;
use crate::config::CONFIG;
use crate::tone::Tone;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Instant, SystemTime};

#[derive(Clone)]
pub(crate) struct Ao {
    /// How dark fully blocked corners get, 0 to about 2.
    pub strength: f32,
    /// How far around a point it looks for surfaces, in game units (a player is 32 wide).
    pub radius: f32,
    /// `SRL_CAPTURE_AO_SHOW=1`: the video shows only the occlusion, on grey (for tuning).
    pub show: bool,
}

#[derive(Clone)]
pub(crate) struct Dof {
    /// The farthest background's blur radius, in 0.5% of the picture's height.
    pub strength: f32,
    /// The sharp distance in game units; None: the followed player with a
    /// camera path (the clock's), else what is at the screen centre.
    pub focus: Option<f32>,
}

#[derive(Clone)]
pub(crate) struct Haze {
    /// How thick: far things are half faded `1000 / density` units past `start`.
    pub density: f32,
    pub start: f32,
    /// Linear RGB; None: the sky's colour near the horizon, the far scene's
    /// where there is little sky (indoors), followed slowly.
    pub colour: Option<[f32; 3]>,
    /// How much of the sky overhead it covers, 0-1: 0 clears above the
    /// horizon (a hazy day), 1 the whole sky (a snowstorm: no skybox shows).
    pub sky: f32,
    /// The 3D skybox's scenery fades by its own distance times this (1: as
    /// near as its miniature, the sky_camera's scale: its real distance); 0
    /// without a 3D skybox: taken as sky.
    pub skybox_reach: f32,
}

#[derive(Clone)]
pub(crate) struct Shafts {
    /// How bright, 0 to 4.
    pub strength: f32,
    /// How far they reach from the sky toward the camera, as a share of the
    /// way to the sun on screen, 0.1 to 1.
    pub length: f32,
    /// Linear RGB, the sun's (the runner reads it from the map) or chosen.
    pub colour: [f32; 3],
    /// Toward the sun in the map's coordinates (x, y, z up), unit length.
    pub sun: [f32; 3],
}

/// Screen-space bounced light: lit surfaces tint nearby ones with their colour.
#[derive(Clone)]
pub(crate) struct Bounce {
    /// How much light bounces, 0 to 4.
    pub light: f32,
    /// How far it reaches, in game units.
    pub radius: f32,
    /// `SRL_CAPTURE_BOUNCE_SHOW=1`: the video shows only the bounced light (for tuning).
    pub show: bool,
}

/// Falling snow or rain (falling.wgsl).
#[derive(Clone)]
pub(crate) struct Falling {
    pub rain: bool,
    /// How many, 1 the usual (snow a flake per 48-unit cell, rain 1.5 drops per 40x40x64), up to 3.
    pub amount: f32,
    /// Units a second across the map (x, y).
    pub wind: [f32; 2],
}

/// Weather (docs/weather.md), with the map's open-sky grid (open_sky.rs).
#[derive(Clone)]
pub(crate) struct Weather {
    /// How much snow lies on open surfaces facing up, 0 (none) to 1, at the
    /// recording's end; `snow_from` at its start, building up in between.
    pub snow: f32,
    pub snow_from: Option<f32>,
    /// `SRL_CAPTURE_OPEN_SKY_SHOW=1`: sheltered surfaces tinted blue (for checking the grid).
    pub show_open: bool,
    /// The sky made overcast, 0-1 (overcast.wgsl).
    pub overcast: f32,
    /// srl_tickrate draws motion blur's long frame plain (`SRL_PLAIN_FRAME=1`),
    /// which lights the snow and the overcast: room for it.
    pub plain: bool,
    pub falling: Option<Falling>,
    /// Christmas lights under roofs' and walls' edges, 0-1: how many of
    /// the strings hang (decor.wgsl).
    pub lights: f32,
}

impl Weather {
    /// The snow's amount `progress` (0-1) through the recording; None (the
    /// viewfinder, no length): the end's.
    pub(crate) fn snow_at(&self, progress: Option<f32>) -> f32 {
        match (self.snow_from, progress) {
            (Some(from), Some(t)) => from + (self.snow - from) * t.clamp(0.0, 1.0),
            _ => self.snow,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Look {
    pub ao: Option<Ao>,
    pub dof: Option<Dof>,
    pub haze: Option<Haze>,
    pub shafts: Option<Shafts>,
    pub bounce: Option<Bounce>,
    /// Motion blur's gap fill (`gap.rs`): each blended frame smeared toward the
    /// next along how far the camera's motion moves each point in a game step.
    pub gap: bool,
    pub weather: Option<Weather>,
    /// The picture's colour; needs no depth.
    pub tone: Option<Tone>,
    /// The map's 3D skybox, its sky_camera's scale (`SRL_CAPTURE_SKYBOX`, the
    /// runner's; the miniature is the world at 1 / scale): haze and settled
    /// snow take its scenery as part of the world (track.rs `sky_due`).
    pub skybox: Option<f32>,
}

fn skybox(v: Option<String>) -> Option<f32> {
    v?.trim().parse::<f32>().ok().filter(|s| s.is_finite()).map(|s| s.clamp(1.0, 256.0))
}

impl Look {
    /// Whether any effect from the depth is on (the colour isn't one).
    pub(crate) fn any(&self) -> bool {
        self.ao.is_some()
            || self.dof.is_some()
            || self.haze.is_some()
            || self.shafts.is_some()
            || self.bounce.is_some()
            || self.gap
            || self.weather.is_some()
    }

    /// The effects worked out once per video frame, on the blended frame.
    pub(crate) fn per_video_frame(&self) -> bool {
        self.dof.is_some() || self.shafts.is_some() || self.bounce.is_some()
    }

    /// Whether every blended game frame needs the depth; depth of field and
    /// light shafts work on the finished video frame, so alone they read the
    /// last one's.
    pub(crate) fn every_sample(&self) -> bool {
        self.ao.is_some() || self.haze.is_some() || self.gap || self.weather.is_some()
    }

    /// Where the gap fill's camera and motion start in the depth's buffer
    /// (depth.wgsl `look`), after the other effects', for a picture of
    /// `points` half-resolution points.
    pub(crate) fn gap_base(&self, points: u64) -> u64 {
        if self.bounce.is_some() { 2 * points + 4 } else { points + 3 }
    }

    /// Where the per-pixel distances start (depth.wgsl `pixels_base`), which
    /// keep depth of field and weather sharp at full resolution: after the
    /// gap fill's part.
    pub(crate) fn pixels_base(&self, points: u64) -> u64 {
        self.gap_base(points) + if self.gap { 4 + points } else { 0 }
    }

    /// Where the weather's per-point values start (depth.wgsl `look_at`):
    /// after the per-pixel distances and, with weather, each pixel's other
    /// surface and settled snow (depth.wgsl `other_base`, `snow_pixels_base`).
    pub(crate) fn weather_base(&self, points: u64) -> u64 {
        self.pixels_base(points)
            + if self.dof.is_some() || self.weather.is_some() { points } else { 0 }
            + if self.weather.is_some() { 2 * points } else { 0 }
    }

    /// Whether the plain frame's parts are in the depth's buffer (overcast.wgsl).
    pub(crate) fn plain_room(&self) -> bool {
        self.weather.as_ref().is_some_and(|w| w.plain)
    }

    /// Where the plain frame's camera goes (overcast.wgsl `plain_camera`):
    /// after the weather's points, the scene's brightness, each point's
    /// change to its light and each point's plain colour.
    pub(crate) fn plain_camera_at(&self, points: u64) -> u64 {
        self.weather_base(points) + 3 * points + 1
    }

    /// Where falling snow and rain's coverage of each point's 2x2 pixels goes
    /// (falling.wgsl): after the weather's other parts.
    pub(crate) fn falling_base(&self, points: u64) -> u64 {
        // The weather's points, then the scene's brightness (depth.wgsl `scene_light_at`);
        // with the plain frame, its parts, its camera and the overcast's followed values.
        if self.plain_room() {
            return self.plain_camera_at(points) + 5;
        }
        self.weather_base(points) + if self.weather.is_some() { points + 1 } else { 0 }
    }

    /// Where the players' places go (settled.wgsl `in_player`): after falling
    /// snow and rain's coverage; 0 without weather.
    pub(crate) fn players_at(&self, points: u64) -> u64 {
        if self.weather.is_some() { self.falling_base(points) + points } else { 0 }
    }

    /// Where the settled snow kept for a video frame's other blended frames
    /// goes (settled.wgsl `kept_snow`): its camera (4 vec4s), then per point
    /// its 2x2 pixels' snow and their distances; after the players.
    pub(crate) fn snow_keep_at(&self, points: u64) -> u64 {
        if self.weather.is_some() { self.players_at(points) + 1 + PLAYERS_MOST as u64 } else { 0 }
    }

    /// Where each point's 2x2 pixels' Christmas lights go (decor.wgsl), after
    /// the kept snow.
    pub(crate) fn decor_at(&self, points: u64) -> u64 {
        if self.weather.is_some() { self.snow_keep_at(points) + 4 + 2 * points } else { 0 }
    }

    /// The depth's buffer's size in vec4s.
    pub(crate) fn buffer_len(&self, points: u64) -> u64 {
        if self.weather.is_some() { self.decor_at(points) + points } else { self.falling_base(points) }
    }
}

fn var(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

/// `rrggbb` (sRGB, as a picture shows it) to linear light.
fn colour(hex: &str) -> Option<[f32; 3]> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let mut c = [0.0; 3];
    for (i, v) in c.iter_mut().enumerate() {
        let s = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()? as f32 / 255.0;
        *v = if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
    }
    Some(c)
}

/// From the environment the runner sets: `SRL_CAPTURE_AO=<strength>` (with
/// `_RADIUS`, 48, and `_SHOW`), `SRL_CAPTURE_DOF=<strength>` (with `_FOCUS`,
/// game units or auto), `SRL_CAPTURE_HAZE=<density>` (with `_START`, 0,
/// `_COLOUR`, rrggbb or auto, and `_SKY`, 0-1), `SRL_CAPTURE_SHAFTS=<strength>` (with
/// `_LENGTH`, 0.5, `_COLOUR`, rrggbb, and `_SUN`, "x y z" toward the sun:
/// without it there are none), `SRL_CAPTURE_BOUNCE=<strength>` (with
/// `_RADIUS`, 128, and `_SHOW`), `SRL_CAPTURE_GAP_FILL=1` (only with motion
/// blur), `SRL_CAPTURE_WEATHER_SNOW=<amount>` (with `_FROM`, the amount at the
/// start), `_OVERCAST`, `_FALLING=snow|rain` (with `_FALLING_AMOUNT`, 1, and
/// `_WIND`, "x y" units a second), `_LIGHTS` and `SRL_CAPTURE_OPEN_SKY_SHOW=1` (all with the map's
/// `SRL_CAPTURE_OPEN_SKY`), `SRL_CAPTURE_TONE` (tone.rs).
fn read(var: &dyn Fn(&str) -> Option<String>) -> Look {
    let number = |k: &str| var(k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite());
    Look {
        ao: number("SRL_CAPTURE_AO").filter(|s| *s > 0.0).map(|s| Ao {
            strength: s.min(4.0),
            radius: number("SRL_CAPTURE_AO_RADIUS").unwrap_or(48.0).clamp(1.0, 512.0),
            show: var("SRL_CAPTURE_AO_SHOW").is_some_and(|v| v == "1"),
        }),
        dof: number("SRL_CAPTURE_DOF").filter(|s| *s > 0.0).map(|s| Dof {
            strength: s.min(4.0),
            focus: number("SRL_CAPTURE_DOF_FOCUS").filter(|f| *f > 0.0).map(|f| f.clamp(8.0, 65536.0)),
        }),
        haze: number("SRL_CAPTURE_HAZE").filter(|d| *d > 0.0).map(|d| Haze {
            density: d.min(16.0),
            start: number("SRL_CAPTURE_HAZE_START").unwrap_or(0.0).clamp(0.0, 65536.0),
            colour: var("SRL_CAPTURE_HAZE_COLOUR").and_then(|c| colour(&c)),
            sky: number("SRL_CAPTURE_HAZE_SKY").unwrap_or(0.0).clamp(0.0, 1.0),
            skybox_reach: skybox(var("SRL_CAPTURE_SKYBOX")).map_or(0.0, |scale| {
                1.0 + (scale - 1.0) * number("SRL_CAPTURE_HAZE_SKYBOX").unwrap_or(0.25).clamp(0.0, 1.0)
            }),
        }),
        shafts: number("SRL_CAPTURE_SHAFTS").filter(|s| *s > 0.0).and_then(|s| {
            Some(Shafts {
                strength: s.min(4.0),
                length: number("SRL_CAPTURE_SHAFTS_LENGTH").unwrap_or(0.5).clamp(0.1, 1.0),
                colour: var("SRL_CAPTURE_SHAFTS_COLOUR").and_then(|c| colour(&c)).unwrap_or([1.0, 0.9, 0.75]),
                sun: sun(&var("SRL_CAPTURE_SHAFTS_SUN")?)?,
            })
        }),
        bounce: number("SRL_CAPTURE_BOUNCE").filter(|s| *s > 0.0).map(|s| Bounce {
            light: s.min(4.0),
            radius: number("SRL_CAPTURE_BOUNCE_RADIUS").unwrap_or(128.0).clamp(16.0, 1024.0),
            show: var("SRL_CAPTURE_BOUNCE_SHOW").is_some_and(|v| v == "1"),
        }),
        gap: var("SRL_CAPTURE_GAP_FILL").is_some_and(|v| v == "1") && CONFIG.blur_frames > 1,
        weather: {
            let amount = |k: &str| number(k).map(|a| a.clamp(0.0, 1.0));
            let w = Weather {
                snow: amount("SRL_CAPTURE_WEATHER_SNOW").unwrap_or(0.0),
                snow_from: amount("SRL_CAPTURE_WEATHER_SNOW_FROM"),
                show_open: var("SRL_CAPTURE_OPEN_SKY_SHOW").is_some_and(|v| v == "1"),
                overcast: amount("SRL_CAPTURE_WEATHER_OVERCAST").unwrap_or(0.0),
                plain: var("SRL_PLAIN_FRAME").is_some_and(|v| v == "1") && CONFIG.blur_mult > CONFIG.blur_frames,
                falling: var("SRL_CAPTURE_WEATHER_FALLING")
                    .filter(|k| k == "snow" || k == "rain")
                    .map(|k| Falling {
                        rain: k == "rain",
                        amount: number("SRL_CAPTURE_WEATHER_FALLING_AMOUNT").unwrap_or(1.0).clamp(0.0, 3.0),
                        wind: var("SRL_CAPTURE_WEATHER_WIND").map_or([0.0; 2], |v| wind(&v)),
                    })
                    .filter(|f| f.amount > 0.0),
                lights: amount("SRL_CAPTURE_WEATHER_LIGHTS").unwrap_or(0.0),
            };
            let any = w.snow > 0.0
                || w.snow_from.is_some_and(|a| a > 0.0)
                || w.show_open
                || w.overcast > 0.0
                || w.falling.is_some()
                || w.lights > 0.0;
            (OPEN_SKY.is_some() && any).then_some(w)
        },
        tone: var("SRL_CAPTURE_TONE").and_then(|v| Tone::parse(&v)),
        skybox: skybox(var("SRL_CAPTURE_SKYBOX")),
    }
}

/// Whether the colour's buffer is needed: in the viewfinder always (it can be turned on), else when set.
pub(crate) fn tone_room() -> bool {
    CONFIG.viewfinder || LOOK.tone.is_some()
}

/// What the layer is set up for: the settings (renders), or in the live
/// viewfinder every effect, so the app's changes show while the game is open
/// (`now`): those off start at nothing. Light shafts only with the map's sun.
pub(crate) static LOOK: LazyLock<Look> = LazyLock::new(|| {
    let set = read(&var);
    if !CONFIG.viewfinder {
        return set;
    }
    let sun = var("SRL_CAPTURE_SHAFTS_SUN").and_then(|v| sun(&v));
    Look {
        ao: set.ao.clone().or(Some(Ao { strength: 0.0, radius: 48.0, show: false })),
        dof: set.dof.clone().or(Some(Dof { strength: 0.0, focus: None })),
        // Colour None: the sky is read, for when the haze's colour goes to auto.
        haze: Some(Haze { density: 0.0, start: 0.0, colour: None, sky: 0.0, skybox_reach: 0.0 }),
        shafts: set.shafts.clone().or(sun.map(|sun| Shafts { strength: 0.0, length: 0.5, colour: [1.0; 3], sun })),
        bounce: set.bounce.clone().or(Some(Bounce { light: 0.0, radius: 128.0, show: false })),
        gap: set.gap,
        weather: set.weather.clone().or(OPEN_SKY.as_ref().map(|_| Weather {
            snow: 0.0,
            snow_from: None,
            show_open: false,
            overcast: 0.0,
            plain: false,
            falling: None,
            lights: 0.0,
        })),
        tone: set.tone.clone(),
        skybox: set.skybox,
    }
});

/// The live viewfinder's settings file (`SRL_CAPTURE_LOOK_FILE`, `KEY=value`
/// lines of the same variables), how often it is looked at, and what it said.
struct Live {
    file: Option<std::path::PathBuf>,
    checked: Option<Instant>,
    modified: Option<SystemTime>,
    look: Arc<Look>,
}

static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(|| {
    let file = if CONFIG.viewfinder { var("SRL_CAPTURE_LOOK_FILE").map(Into::into) } else { None };
    Mutex::new(Live { file, checked: None, modified: None, look: Arc::new(read(&var)) })
});

/// The effects' strengths now: the settings, or in the live viewfinder the
/// file the app rewrites (read again when it changes, looked at 5 times a
/// second). What's off here is skipped; LOOK says what there is room for.
pub(crate) fn now() -> Arc<Look> {
    let mut live = LIVE.lock().unwrap();
    let Some(file) = live.file.clone() else { return live.look.clone() };
    if live.checked.is_some_and(|t| t.elapsed().as_millis() < 200) {
        return live.look.clone();
    }
    live.checked = Some(Instant::now());
    let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    if modified.is_some() && modified != live.modified {
        live.modified = modified;
        if let Ok(text) = std::fs::read_to_string(&file) {
            let vars: HashMap<String, String> = text
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .filter(|(_, v)| !v.is_empty())
                .collect();
            // The sun and the tuning switches stay as the game started.
            let get = |k: &str| {
                vars.get(k).cloned().or_else(|| if k.ends_with("_SUN") || k.ends_with("_SHOW") { var(k) } else { None })
            };
            let mut look = read(&get);
            look.gap = LOOK.gap;
            look.shafts = look.shafts.filter(|_| LOOK.shafts.is_some());
            live.look = Arc::new(look);
        }
    }
    live.look.clone()
}

/// "x y" units a second, each within 400.
fn wind(v: &str) -> [f32; 2] {
    let n: Vec<f32> = v.split_whitespace().filter_map(|t| t.parse().ok()).filter(|f: &f32| f.is_finite()).collect();
    match n[..] {
        [x, y] => [x.clamp(-400.0, 400.0), y.clamp(-400.0, 400.0)],
        _ => [0.0; 2],
    }
}

/// "x y z", any length but zero, to a unit vector.
fn sun(v: &str) -> Option<[f32; 3]> {
    let n: Vec<f32> = v.split_whitespace().filter_map(|t| t.parse().ok()).filter(|f: &f32| f.is_finite()).collect();
    let [x, y, z] = n[..] else { return None };
    let len = (x * x + y * y + z * z).sqrt();
    (len > 1e-6).then(|| [x / len, y / len, z / len])
}

/// Log lines saying what is on: in the live viewfinder what the app has set
/// now (LOOK there is only the room, every effect at nothing).
pub(crate) fn describe() -> Vec<String> {
    let look = if CONFIG.viewfinder { now() } else { Arc::new(LOOK.clone()) };
    let mut v = Vec::new();
    if let Some(a) = &look.ao {
        v.push(format!("ambient occlusion: strength {}, radius {} units", a.strength, a.radius));
    }
    if let Some(d) = &look.dof {
        let focus = d
            .focus
            .map_or("the followed player with a camera path, else the screen centre".into(), |f| format!("{f} units"));
        v.push(format!("depth of field: strength {}, focus on {focus}", d.strength));
    }
    if let Some(h) = &look.haze {
        let colour = h.colour.map_or("auto (the sky's, indoors the far walls')".into(), |c| format!("{c:?} (linear)"));
        v.push(format!(
            "distance haze: density {}, from {} units, colour {colour}, over {} of the sky overhead, \
             the 3D skybox's scenery at {} times its distance",
            h.density, h.start, h.sky, h.skybox_reach
        ));
    }
    if let Some(s) = &look.shafts {
        v.push(format!(
            "light shafts: strength {}, length {}, colour {:?} (linear), toward the sun {:?}",
            s.strength, s.length, s.colour, s.sun
        ));
    } else if var("SRL_CAPTURE_SHAFTS").and_then(|v| v.trim().parse::<f32>().ok()).is_some_and(|s| s > 0.0) {
        v.push("light shafts: no sun given (the map has none), so none".into());
    }
    if let Some(b) = &look.bounce {
        v.push(format!("bounced light: strength {}, radius {} units", b.light, b.radius));
    }
    if let Some(w) = &look.weather {
        match w.snow_from {
            Some(from) => v.push(format!("weather: snow building from {from} to {}", w.snow)),
            None if w.snow > 0.0 => v.push(format!("weather: snow {}", w.snow)),
            None => {}
        }
        if w.show_open {
            v.push("weather: sheltered surfaces tinted blue (the open-sky check)".into());
        }
        if w.overcast > 0.0 {
            v.push(format!("weather: overcast {}", w.overcast));
        }
        if let Some(f) = &w.falling {
            v.push(format!(
                "weather: falling {} x{}, wind {:?} units a second{}",
                if f.rain { "rain" } else { "snow" },
                f.amount,
                f.wind,
                if f.rain { ", over a quarter of the shutter" } else { "" }
            ));
        }
        if w.lights > 0.0 {
            v.push(format!("weather: Christmas lights {}", w.lights));
        }
        if w.plain {
            v.push("weather: lit by the plain frame (motion blur's long frame, drawn plain)".into());
        }
    } else if var("SRL_CAPTURE_WEATHER_SNOW").is_some() && OPEN_SKY.is_none() {
        v.push("weather: no open-sky grid for this map, so none".into());
    }
    if look.gap {
        v.push("motion blur's gap fill: each blended frame smeared toward the next along the camera's motion".into());
    }
    v
}

/// The game's camera when the clock can't say: Source's field of view is 90
/// degrees across a 4:3 picture, so the vertical one is the same at any width.
const TAN_Y: f32 = 0.75;
/// Source's near plane, in game units.
pub(crate) const NEAR: f32 = 7.0;
/// Source's far plane when the clock can't say: the map's largest extent
/// (`r_mapextents`, 16384) times the square root of 3.
pub(crate) const FAR: f32 = 28377.92;

/// The camera of one frame: the horizontal field of view in degrees (as the
/// game has widened it for the window), the pitch, down positive, the yaw
/// and the roll (the light shafts' sun is placed with them, the haze's sky
/// with pitch and roll); the position in game units (zeros if unknown); with
/// a camera path the distance to the followed player along the view (the
/// depth of field focuses there); the game time in seconds the clock says
/// it shows (falling snow and rain move by it); the far plane the depth runs
/// out to (a map's fog can set it nearer); the players drawn (settled snow
/// stays off them).
#[derive(Clone, Copy, Default)]
pub(crate) struct View {
    pub fov: Option<f32>,
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    pub origin: [f32; 3],
    pub focus: Option<f32>,
    pub time: Option<f64>,
    pub far: Option<f32>,
    pub players: Players,
}

/// The most players a frame tells the layer of (the clock's `PLAYERS_MOST`: a race's runners).
pub(crate) const PLAYERS_MOST: usize = 64;

/// Where the players a frame shows stand (feet, game units): the followed
/// player away from the eye, a race's runners (clock/srl_clock_runners.h).
#[derive(Clone, Copy)]
pub(crate) struct Players {
    pub n: usize,
    pub at: [[f32; 3]; PLAYERS_MOST],
}

impl Default for Players {
    fn default() -> Self {
        Players { n: 0, at: [[0.0; 3]; PLAYERS_MOST] }
    }
}

impl Players {
    /// As the shader reads them (settled.wgsl `in_player`): how many, then each one's feet, a vec4 apiece.
    pub(crate) fn words(&self) -> Vec<f32> {
        let mut w = vec![self.n as f32, 0.0, 0.0, 0.0];
        for a in &self.at[..self.n] {
            w.extend_from_slice(&[a[0], a[1], a[2], 0.0]);
        }
        w
    }
}

/// The largest depth of field blur radius, in half-resolution pixels.
pub(crate) fn dof_radius(look: &Look, height: u32) -> f32 {
    look.dof.as_ref().map_or(0.0, |d| d.strength * 0.005 * height as f32 * 0.5)
}

/// How far a followed value moves per depth read to cover most of the way in
/// `seconds` of video: reads come once per blended game frame, or per video
/// frame (`every_sample`).
pub(super) fn rate(seconds: f32) -> f32 {
    let fps = CONFIG
        .fps
        .split_once('/')
        .and_then(|(a, b)| Some(a.parse::<f32>().ok()? / b.parse::<f32>().ok()?))
        .or_else(|| CONFIG.fps.parse().ok())
        .unwrap_or(60.0);
    let reads = if LOOK.every_sample() { CONFIG.blur_frames as f32 } else { 1.0 };
    1.0 - (-1.0 / (fps * reads * seconds)).exp()
}

/// Tangents of half the view's field of view across and up.
pub(crate) fn tangents(view: &View, w: u32, h: u32) -> (f32, f32) {
    match view.fov {
        Some(fov) => {
            let tx = (fov.to_radians() * 0.5).tan();
            (tx, tx * h as f32 / w as f32)
        }
        None => (TAN_Y * w as f32 / h as f32, TAN_Y),
    }
}
