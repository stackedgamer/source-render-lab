// The settings from SRL_* variables, for the one-file command line (docs/runner.md).

use super::{as_commands, Settings};
use serde_json::Value;

impl Settings {
    /// The settings the one-file command line uses: the defaults changed by
    /// the SRL_* variables (docs/runner.md). Every other SRL_* variable passes
    /// through to the game (the layer's other SRL_CAPTURE_*, SRL_CLOCK_TIMING).
    pub fn from_env() -> Result<Settings, String> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let mut s = Settings::default();
        let parse = |k: &str, d: &str| -> Result<f64, String> {
            let v = var(k).unwrap_or_else(|| d.to_string());
            v.trim().parse::<f64>().map_err(|_| format!("{k} should be a number, not {v}"))
        };
        let flag = |k: &str, d: bool| var(k).map(|v| v != "0").unwrap_or(d);
        s.width = parse("CSS_W", "1920")? as u32;
        s.height = parse("CSS_H", "1080")? as u32;
        s.fps = parse("SRL_CAPTURE_FPS", "60")? as u32;
        s.blur_samples = parse("SRL_CAPTURE_BLUR_MULT", "64")? as u32;
        s.exposure = parse("SRL_CAPTURE_BLUR_EXPOSURE", "0.25")?;
        s.commands = as_commands(&var("SRL_RENDER_CMDS").unwrap_or_default());
        s.encoder = var("SRL_ENCODER").unwrap_or_else(|| "auto".into());
        s.audio_delay_ms = parse("SRL_AUDIO_DELAY_MS", "0")?;
        s.hash = var("SRL_RENDER_HASH").is_some();
        s.lossless = var("SRL_RENDER_LOSSLESS").is_some();
        s.weapon = var("SRL_WEAPON").unwrap_or_default();
        s.weapon_fire = flag("SRL_WEAPON_FIRE", false);
        s.steps_in_game = flag("SRL_STEPS_IN_GAME", false);
        s.map_sound = flag("SRL_MAP_SOUND", true);
        s.fall_damage_sound = flag("SRL_FALL_DAMAGE_SOUND", true);
        s.start_tick = parse("SRL_START_TICK", "1200")? as u32;
        if var("SRL_MOVIE_DELAY_TICKS").is_some() {
            s.movie_delay_ticks = Some(parse("SRL_MOVIE_DELAY_TICKS", "")? as u32);
        }
        s.demo_commands = as_commands(&var("SRL_DEMO_CMDS").unwrap_or_default());
        s.clock = flag("SRL_CLOCK", true);
        s.skip_readback = flag("SRL_SKIP_READBACK", true);
        s.threaded_drawing = flag("SRL_THREADED_DRAWING", s.threaded_drawing);
        s.smooth_demo_camera = flag("SRL_SMOOTH_DEMO_CAMERA", s.smooth_demo_camera);
        s.fast_files = flag("SRL_FAST_FILES", true);
        s.capture_args = var("SRL_CAPTURE_ARGS").unwrap_or_default();
        if let Some(d) = var("SRL_DETAIL") {
            s.set("detail", &Value::String(d))?;
        }
        s.hdr = flag("SRL_HDR", true);
        s.antialias = parse("SRL_ANTIALIAS", "4")? as u32;
        s.blur_antialias = parse("SRL_BLUR_ANTIALIAS", "0")?.clamp(0.0, 1.0);
        s.shutter_fade = parse("SRL_SHUTTER_FADE", "0")?.clamp(0.0, 1.0);
        if let Some(b) = var("SRL_BIT_DEPTH") {
            s.set(
                "bit_depth",
                &Value::from(b.trim().parse::<i64>().map_err(|_| format!("SRL_BIT_DEPTH should be 8 or 10, not {b}"))?),
            )?;
        }
        s.look.from_env(var)?;
        if let Some(o) = var("SRL_OVERLAYS") {
            let v: Value = serde_json::from_str(&o).map_err(|e| format!("SRL_OVERLAYS isn't JSON: {e}"))?;
            s.set("overlays", &v)?;
        }
        if let Some(o) = var("SRL_OVERLAY_OUTPUT") {
            s.set("overlay_output", &Value::String(o))?;
        }
        s.env = std::env::vars()
            .filter(|(k, v)| k.starts_with("SRL_") && !SCRIPT_VARIABLES.contains(&k.as_str()) && !v.is_empty())
            .collect();
        Ok(s)
    }
}

/// The variables from_env reads or the game's environment sets; not passed through.
const SCRIPT_VARIABLES: &[&str] = &[
    "SRL_CAPTURE_FPS",
    "SRL_CAPTURE_BITS",
    "SRL_BIT_DEPTH",
    "SRL_BLUR_ANTIALIAS",
    "SRL_SHUTTER_FADE",
    "SRL_CAPTURE_SHUTTER_FADE",
    "SRL_CAPTURE_BLUR_MULT",
    "SRL_CAPTURE_BLUR_EXPOSURE",
    "SRL_CAPTURE_AO",
    "SRL_CAPTURE_AO_RADIUS",
    "SRL_CAPTURE_DOF",
    "SRL_CAPTURE_DOF_FOCUS",
    "SRL_CAPTURE_HAZE",
    "SRL_CAPTURE_HAZE_START",
    "SRL_CAPTURE_HAZE_COLOUR",
    "SRL_CAPTURE_HAZE_SKY",
    "SRL_CAPTURE_HAZE_SKYBOX",
    "SRL_CAPTURE_TONE",
    "SRL_CAPTURE_COLOUR",
    "SRL_CAPTURE_ARGS",
    "SRL_CAPTURE_OUT",
    "SRL_CAPTURE_FRAMES",
    "SRL_CAPTURE_START_FILE",
    "SRL_CLOCK_RATE",
    "SRL_CLOCK_START_FILE",
    "SRL_CLOCK_LIB",
    "SRL_RENDER_CMDS",
    "SRL_ENCODER",
    "SRL_AUDIO_DELAY_MS",
    "SRL_RENDER_HASH",
    "SRL_RENDER_LOSSLESS",
    "SRL_WEAPON",
    "SRL_WEAPON_FIRE",
    "SRL_STEPS_IN_GAME",
    "SRL_START_TICK",
    "SRL_MOVIE_DELAY_TICKS",
    "SRL_DEMO_CMDS",
    "SRL_CLOCK",
    "SRL_SKIP_READBACK",
    "SRL_THREADED_DRAWING",
    "SRL_SMOOTH_DEMO_CAMERA",
    "SRL_FAST_FILES",
    "SRL_FAST_FILES_ROOT",
    "SRL_NO_STEAM_SERVER",
    "SRL_REPLAY_FRAME",
    "SRL_CLEAN_INSTALL",
    "SRL_RUN_LOG",
    "SRL_DETAIL",
    "SRL_ANTIALIAS",
    "SRL_HDR",
    "SRL_OVERLAYS",
    "SRL_OVERLAY_OUTPUT",
    "SRL_LAB_DIR",
];
