// How fast this PC renders, learnt from finished renders, for the time estimates.

use crate::out_dir;
use crate::queue::Item;
/// How fast this PC renders, learnt from finished renders (out/app/speed.json).
/// Per game and resolution: game frames drawn a second while recording with blur, the
/// recording speed without blur (the capture's own limit), and the fixed time
/// per video (starting the game, loading the map, finishing the file).
use crate::PathBuf;
use crate::Settings;
use srl_runner::game::profile::{Profile, CSS};
#[derive(Default, Clone)]
pub(crate) struct SpeedTable {
    pub(crate) by_res: std::collections::BTreeMap<String, Measured>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Measured {
    pub(crate) game_fps: Option<f64>,
    pub(crate) noblur_fps: Option<f64>,
    pub(crate) setup_s: Option<f64>,
    pub(crate) renders: u32,
}

/// Until something is measured: a mid-range desktop at 1080p.
pub(crate) const GUESS: Measured =
    Measured { game_fps: Some(1100.0), noblur_fps: Some(245.0), setup_s: Some(18.0), renders: 0 };

/// TF2 on the same desktop: 160 game frames a second in a 6v6 fight,
/// 400 with a few bots; about 2.5 min to start, load the map and reach a clip.
/// Also the guess for the other games until they have a render of their own.
pub(crate) const GUESS_TF2: Measured =
    Measured { game_fps: Some(250.0), noblur_fps: Some(245.0), setup_s: Some(150.0), renders: 0 };

/// Momentum on the same desktop (1080p): about 480 game frames a
/// second with frame skipping, 275 without blur (720p); about 40 s to start
/// and load the map.
pub(crate) const GUESS_MOMENTUM: Measured =
    Measured { game_fps: Some(480.0), noblur_fps: Some(275.0), setup_s: Some(40.0), renders: 0 };

/// The depth effects' extra time per game frame drawn, at 1080p (lego, 4x
/// MSAA, 64 x 0.25, a mid-range card; docs/capture.md), in proportion to the pixels at
/// others: reading the depth for each blended frame (ambient occlusion,
/// haze, weather), or once per video frame (depth of field, light shafts, bounced light), and each effect's
/// own work on top. The table keeps speeds without them.
const DEPTH_EVERY_MS: f64 = 0.28;
const DEPTH_ONCE_MS: f64 = 0.13;
const AO_MS: f64 = 0.03;
const DOF_MS: f64 = 0.03;
// Hyperion, 2026-11-21: 60.7 video fps off, 48.8 with light shafts.
const SHAFTS_MS: f64 = 0.1;
// Fury and culture, 2026-11-22: 62.2 and 47.3 video fps off, 53.9 and 41.1 with bounced light.
const BOUNCE_MS: f64 = 0.04;
// Lego2, 2026-12-04: the card's time per depth read 0.30 ms with snow, 0.19 with ambient occlusion.
const WEATHER_MS: f64 = 0.14;

fn look_ms(game: &Profile, s: &Settings) -> f64 {
    let (w, h) = (s.width, s.height);
    // Momentum renders without weather (`Item::takes_weather`).
    let weather = s.weather && !game.strata;
    let base = if s.ao || s.haze || weather {
        DEPTH_EVERY_MS
    } else if s.dof || s.shafts || s.bounce {
        DEPTH_ONCE_MS
    } else {
        return 0.0;
    };
    let ms = base
        + if s.ao { AO_MS } else { 0.0 }
        + if s.dof { DOF_MS } else { 0.0 }
        + if s.shafts { SHAFTS_MS } else { 0.0 }
        + if s.bounce { BOUNCE_MS } else { 0.0 }
        + if weather { WEATHER_MS } else { 0.0 };
    ms * (w * h) as f64 / (1920.0 * 1080.0)
}

/// Frames a second with the depth effects' time added (`on`) or taken out.
fn with_look(fps: f64, game: &Profile, s: &Settings, on: bool) -> f64 {
    let ms = 1000.0 / fps + if on { look_ms(game, s) } else { -look_ms(game, s) };
    if ms > 0.0 {
        1000.0 / ms
    } else {
        fps
    }
}

pub(crate) fn res_key(s: &Settings) -> String {
    let (w, h) = (s.width, s.height);
    format!("{w}x{h}")
}

/// The table's key: the resolution for CS:S (as before games were told
/// apart), "<game folder>/<resolution>" for the others.
fn key(game: &Profile, s: &Settings) -> String {
    if *game == CSS {
        res_key(s)
    } else {
        format!("{}/{}", game.folder, res_key(s))
    }
}

fn game_of(key: &str) -> &str {
    key.split_once('/').map_or(CSS.folder, |(g, _)| g)
}

/// Game frames drawn per video frame: the blended ones plus one (the frames
/// between the shutters are skipped, see docs/capture.md).
pub(crate) fn drawn_per_frame(s: &Settings) -> f64 {
    if s.blur_on {
        (s.samples as f64 * s.exposure as f64).round().max(1.0) + 1.0
    } else {
        1.0
    }
}

pub(crate) fn speed_file() -> PathBuf {
    out_dir().join("speed.json")
}

impl SpeedTable {
    pub(crate) fn load() -> Self {
        let mut t = SpeedTable::default();
        if let Ok(Ok(serde_json::Value::Object(m))) =
            std::fs::read(speed_file()).map(|b| serde_json::from_slice::<serde_json::Value>(&b))
        {
            for (k, e) in m {
                let renders = e["renders"].as_u64().unwrap_or(0) as u32;
                let measured = Measured {
                    game_fps: e["game_fps"].as_f64(),
                    noblur_fps: e["noblur_fps"].as_f64(),
                    setup_s: e["setup_s"].as_f64(),
                    renders,
                };
                t.by_res.insert(k, measured);
            }
        }
        t
    }
    pub(crate) fn save(&self) {
        let m: serde_json::Map<String, serde_json::Value> = self
            .by_res
            .iter()
            .map(|(k, e)| {
                (
                    k.clone(),
                    serde_json::json!({
                        "game_fps": e.game_fps, "noblur_fps": e.noblur_fps, "setup_s": e.setup_s, "renders": e.renders,
                    }),
                )
            })
            .collect();
        let _ = std::fs::write(speed_file(), serde_json::to_vec_pretty(&serde_json::Value::Object(m)).unwrap());
    }
    /// Learns from one finished render (a running average, newer counts more).
    pub(crate) fn learn(
        &mut self,
        game: &Profile,
        s: &Settings,
        record_fps: f64,
        record_s: f64,
        took: f64,
        frames: f64,
    ) {
        if record_fps <= 0.0 || frames < 30.0 {
            return;
        } // too short to say much
        let e = self.by_res.entry(key(game, s)).or_default();
        let avg = |old: Option<f64>, new: f64| {
            Some(match old {
                Some(o) => o * 0.6 + new * 0.4,
                None => new,
            })
        };
        if s.blur_on {
            e.game_fps = avg(e.game_fps, with_look(record_fps * drawn_per_frame(s), game, s, false));
        } else {
            e.noblur_fps = avg(e.noblur_fps, with_look(record_fps, game, s, false));
        }
        e.setup_s = avg(e.setup_s, (took - record_s).max(0.0));
        e.renders += 1;
        self.save();
    }
    /// (video frames a second, fixed seconds per video, where it comes from)
    pub(crate) fn estimate(&self, game: &Profile, s: &Settings) -> (f64, f64, String) {
        let here = self.by_res.get(&key(game, s)).copied();
        let any = self.by_res.iter().find(|(k, e)| game_of(k) == game.folder && e.game_fps.is_some()).map(|(_, e)| *e);
        let guess = if *game == CSS {
            GUESS
        } else if game.strata {
            GUESS_MOMENTUM
        } else {
            GUESS_TF2
        };
        let pick = |f: fn(&Measured) -> Option<f64>| -> (f64, bool) {
            if let Some(v) = here.and_then(|e| f(&e)) {
                return (v, true);
            }
            if let Some(v) = any.and_then(|e| f(&e)) {
                return (v, false);
            }
            (f(&guess).unwrap(), false)
        };
        let (cap, cap_m) = pick(|e| e.noblur_fps);
        let (game_fps, game_m) = pick(|e| e.game_fps);
        let (cap, game_fps) = (with_look(cap, game, s, true), with_look(game_fps, game, s, true));
        let (setup, _) = pick(|e| e.setup_s);
        let fps = if s.blur_on { (game_fps / drawn_per_frame(s)).min(cap) } else { cap };
        let measured = if s.blur_on { game_m } else { cap_m };
        let n = here.map(|e| e.renders).unwrap_or(0);
        let note = if measured {
            format!("Measured on this PC ({n} {} render{} at {})", game.name, if n == 1 { "" } else { "s" }, res_key(s))
        } else if any.is_some() {
            format!("Estimated from your {} renders at another resolution", game.name)
        } else {
            format!("A rough guess until your first {} render", game.name)
        };
        (fps, setup, note)
    }
}

pub(crate) fn out_fps(s: &Settings) -> f64 {
    s.fps.max(1) as f64
}

pub(crate) fn eta(item: &Item, s: &Settings, speed: &SpeedTable) -> f64 {
    let (fps, setup, _) = speed.estimate(item.game, s);
    item.clip_secs() * out_fps(s) / fps + setup
}

#[cfg(test)]
mod tests {
    use super::*;
    use srl_runner::game::profile::TF2;

    #[test]
    fn games_learn_apart() {
        let s = crate::settings::default_settings();
        let mut t = SpeedTable::default();
        t.by_res.insert(key(&CSS, &s), Measured { game_fps: Some(800.0), setup_s: Some(40.0), renders: 5, ..GUESS });
        // TF2 doesn't borrow CS:S's speed: its own guess until it has one.
        let (_, setup, note) = t.estimate(&TF2, &s);
        assert_eq!(setup, 150.0);
        assert!(note.contains("first TF2 render"));
        t.by_res.insert(key(&TF2, &s), Measured { game_fps: Some(170.0), setup_s: Some(160.0), renders: 1, ..GUESS });
        assert_eq!(t.estimate(&TF2, &s).1, 160.0);
        assert_eq!(t.estimate(&CSS, &s).1, 40.0);
        // CS:S keeps the key it had before games were told apart.
        assert_eq!(key(&CSS, &s), res_key(&s));
        assert_eq!(game_of(&key(&TF2, &s)), "tf");
    }
}
