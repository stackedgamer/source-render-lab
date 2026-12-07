// The job runner (the runner crate) on a thread: the job file the app writes, and a run's handle.

mod check;
mod render;

pub(crate) use check::check_items;
pub(crate) use render::{path_output, start_render, start_render_of_path, stop_render};

use crate::editor::camera::CameraPath;
use crate::lab_dir;
use crate::overlays::job_overlays;
use crate::queue::Item;
use crate::queue::Kind;
use crate::speed_estimate::out_fps;
use crate::PathBuf;
use crate::Settings;
use srl_runner::events::Event;
use srl_runner::overlay::Output;
use srl_runner::session::{Lab, Session};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// The ambient occlusion strength the app's switch renders with (the runner's
/// `ambient_occlusion`; its radius stays the runner's default).
pub(crate) const AO_STRENGTH: f64 = 2.0;

/// How far apart, in pixels, the app's Edges from blur switch shifts the
/// blended frames (the runner's `blur_antialias`): a whole pixel, like
/// supersampling.
pub(crate) const BLUR_AA_SPREAD: f64 = 1.0;

/// The shutter's shape the app's Soft ends switch renders with (the runner's
/// `shutter_fade`): a whole bell, so streaks fade out at both ends.
pub(crate) const SHUTTER_FADE: f64 = 1.0;

pub(crate) fn job_json(items: &[(usize, Item, Settings)], check_only: bool) -> serde_json::Value {
    let jobs: Vec<serde_json::Value> = items
        .iter()
        .map(|(n, it, s)| {
            let ext = ["mkv", "mp4", "mov"][s.format.clamp(0, 2) as usize];
            let (w, h) = (s.width, s.height);
            let out = crate::out_folder::render_dir(s).join(format!("{}-{}.{}", n + 1, sanitize(&it.name), ext));
            let mut j = serde_json::json!({ "name": it.name, "output": out });
            if it.is_race() {
                j["replays"] = it.replays_json();
                j["race_start"] = crate::race_start::job_value(&it.map);
            } else {
                j["input"] = it.path.to_string_lossy().into();
            }
            if !check_only {
                j["blur_samples"] = (if s.blur_on { s.samples } else { 1 }).into();
                j["exposure"] = ((s.exposure as f64 * 1000.0).round() / 1000.0).into();
                j["hud"] = s.hud.into();
                j["viewmodel"] = s.viewmodel.into();
                j["detail"] = srl_runner::game::video::Detail::NAMES[s.detail.clamp(0, 1) as usize].into();
                j["antialias"] = [0, 4, 8][s.edges.clamp(0, 2) as usize].into();
                j["hdr"] = s.hdr.into();
                j["map_sound"] = s.map_sound.into();
                j["fall_damage_sound"] = s.fall_damage.into();
                if it.is_race() {
                    j["ghost_alpha"] = s.ghost_alpha.clamp(0, 255).into();
                    j["ghost_sound"] = s.ghost_sound.into();
                    j["ghost_after_end"] = (if s.ghost_vanish { "vanish" } else { "stand" }).into();
                }
                if let Some(t) = trails_of(it, s).0 {
                    j["trails"] = t.to_json();
                }
                let (model, weapon) = worn(it, s);
                if !weapon.is_empty() {
                    j["weapon"] = weapon.into();
                    if s.weapon_fire {
                        j["weapon_fire"] = true.into();
                    }
                }
                if !model.is_empty() {
                    j["player_model"] = model.into();
                }
                if s.ten_bit {
                    j["bit_depth"] = 10.into();
                }
                if s.soft_shutter && s.blur_on {
                    j["shutter_fade"] = SHUTTER_FADE.into();
                }
                if s.blur_aa && s.blur_on {
                    j["blur_antialias"] = BLUR_AA_SPREAD.into();
                }
                if s.ao {
                    j["ambient_occlusion"] = AO_STRENGTH.into();
                }
                let look = if it.takes_weather() { s.clone() } else { crate::look::without_weather(s) };
                for (k, v) in crate::look::job(&look) {
                    j[k] = v;
                }
                j["width"] = w.into();
                j["height"] = h.into();
                j["fps"] = (out_fps(s) as i64).into();
                // Look's Custom after the toggles' own, so its lines win.
                let mut commands: Vec<String> = if s.chat { vec!["cl_showtextmsg 1".into()] } else { vec![] };
                commands.extend(crate::look_custom::commands(&s.custom));
                if !commands.is_empty() {
                    j["commands"] = commands.into();
                }
                let mut overlays = job_overlays(s, it.kind == Kind::SourceTv);
                // The gap: a race's only, against a runner by the job's place.
                overlays.gap = overlays
                    .gap
                    .filter(|_| it.is_race())
                    .map(|g| srl_runner::overlay::Style { against: it.job_against(g.against), ..g });
                overlays.tags = trails_of(it, s).1;
                if overlays.any() || overlays.tags.is_some() {
                    j["overlays"] = overlays.to_json();
                }
                if overlays.any() {
                    j["overlay_output"] = Output::NAMES[s.overlay_output.clamp(0, 2) as usize].into();
                }
                if it.ticks {
                    j["start"] = (it.start.round() as i64).into();
                    j["end"] = (it.end.round() as i64).into();
                } else {
                    j["start"] = ((it.start * 100.0).round() / 100.0).into();
                    j["end"] = ((it.end * 100.0).round() / 100.0).into();
                }
                if let Some(f) = &it.follow {
                    j["player"] = f.key.clone().into();
                }
            }
            j
        })
        .collect();
    serde_json::json!({ "_about": "Written by the Source Render Lab app.", "jobs": jobs })
}

/// The look effects as the runner has them (what the job file says of them).
pub(crate) fn look_of(s: &Settings) -> srl_runner::settings::Look {
    let mut r = srl_runner::settings::Settings::default();
    let ao = s.ao.then(|| ("ambient_occlusion", serde_json::Value::from(AO_STRENGTH)));
    for (k, v) in crate::look::job(s).into_iter().chain(ao) {
        let _ = r.set(k, &v);
    }
    r.look
}

/// The path trails (CS:S replays) and name tags (a race's only, drawn in the world, not by the overlay feed)
/// as the runner's `trails` and `overlays.tags`, and a race's names and colours in the job's order.
pub(crate) fn trails_of(it: &Item, s: &Settings) -> TrailsOf {
    let trails = crate::trails::runner(s).filter(|_| it.holds_weapon());
    let tags = job_overlays(s, it.kind == Kind::SourceTv).tags.filter(|_| it.is_race());
    let runners =
        it.job_order().into_iter().filter_map(|k| it.race.get(k)).map(|r| (r.name.clone(), r.colour)).collect();
    (trails, tags, runners)
}

pub(crate) type TrailsOf =
    (Option<srl_runner::trails::Trails>, Option<srl_runner::overlay::Style>, Vec<(String, [u8; 3])>);

/// The followed player's model and weapon as the runner's `player_model` and
/// `weapon` ("" each: as recorded), where the file can take them.
pub(crate) fn worn(it: &Item, s: &Settings) -> (String, &'static str) {
    let model = if it.wears_css_model() { s.player_model.to_string() } else { String::new() };
    let weapon = if it.holds_weapon() { crate::settings::WEAPONS[s.weapon.clamp(0, 13) as usize] } else { "" };
    (model, weapon)
}

/// A camera path's job: the item's (queue place `n`), over the path's own part of the run, with its
/// keys there; its video named for its keys ("-camera-path-2-3fa9c1"), so the one made before them
/// stays for the projects using it. None: nothing set up on it yet.
pub(crate) fn path_job(n: usize, it: &Item, s: &Settings, path: &CameraPath) -> Option<serde_json::Value> {
    let part = path.part(it.clip_secs(), it.kind == Kind::SourceTv)?;
    let units = |secs: f64| if it.ticks { secs * it.tickrate } else { secs };
    let mut on_part = it.clone();
    on_part.start = it.start + units(part.0);
    on_part.end = (it.start + units(part.1)).min(it.end);
    let mut j = job_json(&[(n, on_part, s.clone())], false)["jobs"][0].take();
    let keys = path.job_keys(part);
    if keys.camera.is_on() {
        j["camera"] = it.job_camera(&keys.camera).to_json();
    }
    if keys.speed.is_on() {
        j["speed"] = keys.speed.to_json();
    }
    let ext = ["mkv", "mp4", "mov"][s.format.clamp(0, 2) as usize];
    let name = format!("{}-{}-camera-path-{}-{}.{ext}", n + 1, sanitize(&it.name), path.no, path.tag(part));
    j["output"] = crate::out_folder::render_dir(s).join(name).to_string_lossy().into();
    Some(j)
}

pub(crate) fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

/// A render run on its thread; stop() asks it to close the game and end.
pub(crate) struct Running {
    /// Which run: events of a stopped run that arrive late are ignored.
    id: u64,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Stops it and waits until the game is closed (on quitting the app).
    pub(crate) fn stop_and_wait(mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A new run's id.
fn next_id() -> u64 {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    RUNS.fetch_add(1, Ordering::Relaxed)
}

/// Runs a job file on a new thread; each event is handed to `on_event` on
/// that thread, and `on_end` runs once the run is over (finished, stopped or
/// failed: Err holds why the file itself couldn't be used).
fn run_jobs(
    id: u64,
    job_file: PathBuf,
    check_only: bool,
    on_event: impl FnMut(Event) + Send + 'static,
    on_end: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut s = Session::new(Lab::new(&lab_dir()), &flag, on_event);
        let opts = srl_runner::jobs::Options { check_only, only: None };
        let r = srl_runner::jobs::run(&mut s, &job_file, &opts).map(|_| ());
        drop(s);
        on_end(r);
    });
    Running { id, stop, thread: Some(thread) }
}
