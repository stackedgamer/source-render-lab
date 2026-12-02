// Settings in the saved file: the runner's setting names and values where it has them, one mask bit per app field.

use crate::overlays::{overlay_of, style_of};
use crate::settings::WEAPONS;
use crate::Overlay;
use crate::Settings;
use serde_json::{json, Map, Value};
use srl_runner::overlay::{Output, Overlays, Which};

const FORMATS: [&str; 3] = ["mkv", "mp4", "mov"];
const ANTIALIAS: [i64; 3] = [0, 4, 8];
/// The runner's detail names, in the app's order.
const DETAIL: [&str; 2] = srl_runner::game::video::Detail::NAMES;
/// A job's own words; everything else in a job is a setting it changed.
pub(super) const JOB_KEYS: [&str; 14] = [
    "input",
    "name",
    "map",
    "start",
    "end",
    "player",
    "player_name",
    "done",
    "camera",
    "speed",
    "camera_paths",
    "skip",
    "replays",
    "followed",
];

/// A saved video size the runner and the encoders take: even, within the runner's limits.
fn video_size(w: i64, h: i64) -> Option<(i32, i32)> {
    let ok = |n: i64, max: i64| (16..=max).contains(&n) && n % 2 == 0;
    (ok(w, 7680) && ok(h, 4320)).then_some((w as i32, h as i32))
}

fn round(v: f32) -> f64 {
    (v as f64 * 10000.0).round() / 10000.0
}

/// The settings whose bit is in `mask` (all of them for the defaults), as in a job file.
pub(super) fn settings_json(s: &Settings, mask: u64) -> Map<String, Value> {
    let mut m = Map::new();
    let has = |bit: u32| mask & (1 << bit) != 0;
    let pick = |list: &[Value], i: i32| list[i.clamp(0, list.len() as i32 - 1) as usize].clone();
    let mut put = |k: &str, v: Value| {
        m.insert(k.into(), v);
    };
    if has(0) {
        put("blur", s.blur_on.into());
    }
    if has(1) {
        put("blur_samples", s.samples.into());
    }
    if has(2) {
        put("exposure", round(s.exposure).into());
    }
    if has(3) {
        put("hud", s.hud.into());
    }
    if has(4) {
        put("viewmodel", s.viewmodel.into());
    }
    if has(5) {
        put("text_messages", s.chat.into());
    }
    if has(6) {
        put("width", s.width.into());
        put("height", s.height.into());
    }
    if has(7) {
        put("fps", s.fps.into());
    }
    if has(8) {
        put("format", pick(&FORMATS.map(Value::from), s.format));
    }
    if has(9) {
        put("overlay_output", pick(&Output::NAMES.map(Value::from), s.overlay_output));
    }
    let mut ov = Map::new();
    for (w, o) in [
        (Which::Speed, &s.speed),
        (Which::Keys, &s.keys),
        (Which::Timer, &s.timer),
        (Which::Gap, &s.gap),
        (Which::Tags, &s.tags),
    ] {
        let bit = crate::overlays::overlay_bit(w);
        if has(bit) {
            let mut v = style_of(o).to_json(w);
            v["on"] = o.on.into();
            ov.insert(w.name().into(), v);
        }
    }
    if !ov.is_empty() {
        put("overlays", Value::Object(ov));
    }
    if has(13) {
        put("detail", pick(&DETAIL.map(Value::from), s.detail));
    }
    if has(14) {
        put("antialias", pick(&ANTIALIAS.map(Value::from), s.edges));
    }
    if has(17) {
        put("hdr", s.hdr.into());
    }
    if has(28) {
        put("blur_antialias", (if s.blur_aa { crate::runner::BLUR_AA_SPREAD } else { 0.0 }).into());
    }
    if has(29) {
        put("shutter_fade", (if s.soft_shutter { crate::runner::SHUTTER_FADE } else { 0.0 }).into());
    }
    if has(27) {
        put("bit_depth", (if s.ten_bit { 10 } else { 8 }).into());
    }
    if has(32) {
        put("map_sound", s.map_sound.into());
    }
    if has(33) {
        put("fall_damage_sound", s.fall_damage.into());
    }
    if has(34) {
        put("ghost_alpha", s.ghost_alpha.into());
    }
    if has(35) {
        put("ghost_sound", s.ghost_sound.into());
    }
    if has(36) {
        put("ghost_after_end", (if s.ghost_vanish { "vanish" } else { "stand" }).into());
    }
    if has(38) {
        put("trails", crate::trails::json(s));
    }
    if has(18) {
        put("ambient_occlusion", (if s.ao { crate::runner::AO_STRENGTH } else { 0.0 }).into());
    }
    for (k, v) in crate::look::saved(s, mask) {
        put(k, v);
    }
    if has(15) {
        // Look's Custom as written, comments too (the job file the render gets leaves those out).
        put("commands", s.custom.lines().map(|l| Value::from(l.to_string())).collect::<Vec<_>>().into());
    }
    if has(31) {
        put("weapon", WEAPONS[s.weapon.clamp(0, 13) as usize].into());
        put("player_model", s.player_model.as_str().into());
    }
    if has(41) {
        put("weapon_fire", s.weapon_fire.into());
    }
    if has(16) {
        put("output_folder", s.out_folder.as_str().into());
    }
    m
}

/// One overlay from the file: the runner's fields plus "on".
fn read_overlay(w: Which, v: &Value) -> Result<Overlay, String> {
    let name = w.name();
    let mut fields = v.as_object().ok_or(format!("\"overlays\": {name} should be an object of its settings"))?.clone();
    let on = match fields.remove("on") {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(x) => return Err(format!("\"overlays\": {name}'s \"on\" should be true or false, not {x}")),
    };
    let one = Overlays::from_json(&json!({ w.name(): fields }))?;
    Ok(overlay_of(one.get(w).expect("named overlay"), on))
}

/// Settings from a job (or the defaults) over `base`, and the bits of those read.
/// A value that can't be used is left out and said in `problems`.
pub(super) fn read_settings(m: &Map<String, Value>, base: &Settings, problems: &mut Vec<String>) -> (Settings, u64) {
    let mut s = base.clone();
    let mut mask = 0;
    for (k, v) in m {
        if k.starts_with('_') || JOB_KEYS.contains(&k.as_str()) || k == "height" {
            continue;
        }
        let boolean = || v.as_bool().ok_or("true or false");
        let index = |list: &[Value]| list.iter().position(|x| x == v).map(|i| i as i32);
        let r = (|| -> Result<u32, String> {
            Ok(match k.as_str() {
                "blur" => {
                    s.blur_on = boolean()?;
                    0
                }
                "blur_samples" => {
                    s.samples = v.as_i64().filter(|n| (1..=1024).contains(n)).ok_or("a whole number 1-1024")? as i32;
                    1
                }
                "exposure" => {
                    s.exposure =
                        v.as_f64().filter(|e| *e > 0.0 && *e <= 1.0).ok_or("a number above 0, at most 1")? as f32;
                    2
                }
                "hud" => {
                    s.hud = boolean()?;
                    3
                }
                "viewmodel" => {
                    s.viewmodel = boolean()?;
                    4
                }
                "text_messages" => {
                    s.chat = boolean()?;
                    5
                }
                "width" => {
                    let (w, h) = (v.as_i64().unwrap_or(-1), m.get("height").and_then(Value::as_i64).unwrap_or(-1));
                    (s.width, s.height) = video_size(w, h).ok_or("an even width 16-7680 and height 16-4320")?;
                    6
                }
                "fps" => {
                    s.fps = v.as_i64().filter(|n| (1..=1000).contains(n)).ok_or("1 to 1000 frames a second")? as i32;
                    7
                }
                "format" => {
                    s.format = index(&FORMATS.map(Value::from)).ok_or("mkv, mp4 or mov")?;
                    8
                }
                "overlay_output" => {
                    s.overlay_output = index(&Output::NAMES.map(Value::from)).ok_or("video, file or both")?;
                    9
                }
                "overlays" => {
                    let o = v.as_object().ok_or("an object of overlays")?;
                    let mut bits = 0;
                    for (name, x) in o {
                        let Some(w) = Which::ALL.into_iter().find(|w| w.name() == name) else {
                            problems.push(format!("\"overlays\": no overlay \"{name}\""));
                            continue;
                        };
                        match read_overlay(w, x) {
                            Ok(ov) => {
                                *crate::overlays::overlay_mut(&mut s, w as i32) = ov;
                                bits |= 1u64 << crate::overlays::overlay_bit(w);
                            }
                            Err(e) => problems.push(e),
                        }
                    }
                    mask |= bits;
                    return Ok(u32::MAX);
                }
                "detail" => {
                    s.detail = index(&DETAIL.map(Value::from)).ok_or("maximum or fast")?;
                    13
                }
                // Saved before the detail choice (2026-11-21): the best picture,
                // or the game's normal one, whose nearest is Fast.
                "best_quality" => {
                    s.detail = if boolean()? { 0 } else { 1 };
                    13
                }
                "antialias" => {
                    s.edges = index(&ANTIALIAS.map(Value::from)).ok_or("0, 4 or 8")?;
                    14
                }
                "hdr" => {
                    s.hdr = boolean()?;
                    17
                }
                "blur_antialias" => {
                    s.blur_aa = v.as_f64().ok_or("0-1 of a pixel, 0 = off")? > 0.0;
                    28
                }
                "shutter_fade" => {
                    s.soft_shutter = v.as_f64().ok_or("0-1, 0 = off")? > 0.0;
                    29
                }
                "bit_depth" => {
                    s.ten_bit = match v.as_i64() {
                        Some(8) => false,
                        Some(10) => true,
                        _ => return Err("8 or 10".into()),
                    };
                    27
                }
                "ambient_occlusion" => {
                    s.ao = v.as_f64().ok_or("a strength, 0 = off")? > 0.0;
                    18
                }
                k if crate::look::KEYS.contains(&k) => crate::look::read(&mut s, k, v)?,
                "commands" => {
                    let lines = match v {
                        Value::String(t) => Some(t.clone()),
                        Value::Array(a) => {
                            a.iter().map(|x| x.as_str()).collect::<Option<Vec<_>>>().map(|l| l.join("\n"))
                        }
                        _ => None,
                    };
                    s.custom = lines.ok_or("a list of console commands")?.into();
                    15
                }
                "weapon" => {
                    s.weapon = index(&WEAPONS.map(Value::from)).ok_or("\"\" or a weapon from the list, e.g. usp")?;
                    31
                }
                "weapon_fire" => {
                    s.weapon_fire = v.as_bool().ok_or("true or false")?;
                    41
                }
                "player_model" => {
                    let name = v.as_str().filter(|n| srl_runner::camera::player_model(n).is_ok());
                    s.player_model = name.ok_or("\"\", a model like ct_gign, or models/player/….mdl")?.into();
                    31
                }
                "map_sound" => {
                    s.map_sound = boolean()?;
                    32
                }
                "fall_damage_sound" => {
                    s.fall_damage = boolean()?;
                    33
                }
                "ghost_alpha" => {
                    s.ghost_alpha = v.as_i64().filter(|a| (0..=255).contains(a)).ok_or("a number 0-255")? as i32;
                    34
                }
                "ghost_sound" => {
                    s.ghost_sound = boolean()?;
                    35
                }
                "ghost_after_end" => {
                    s.ghost_vanish = match v.as_str() {
                        Some("stand") => false,
                        Some("vanish") => true,
                        _ => return Err("\"stand\" or \"vanish\"".into()),
                    };
                    36
                }
                "trails" => {
                    crate::trails::read(&mut s, v)?;
                    38
                }
                "output_folder" => {
                    s.out_folder = v.as_str().ok_or("a folder")?.into();
                    16
                }
                _ => return Err("an unknown setting".into()),
            })
        })();
        match r {
            Ok(u32::MAX) => {}
            Ok(bit) => mask |= 1 << bit,
            Err(e) if e == "an unknown setting" => problems.push(format!("unknown setting \"{k}\"")),
            Err(e) => problems.push(format!("\"{k}\" should be {e}, not {v}")),
        }
    }
    (s, mask)
}
