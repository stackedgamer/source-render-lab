// Rendering the queue with the runner: progress per row, Stop, and what the speed estimate learns.

use super::{job_json, next_id, run_jobs};
use crate::editor::camera::Rendering;
use crate::out_dir;
use crate::queue::refresh;
use crate::queue::Item;
use crate::queue::State;
use crate::queue::APP;
use crate::settings::effective;
use crate::toast::toast;
use crate::AppWindow;
use crate::PathBuf;
use crate::Settings;
use slint::ComponentHandle;
use slint::Weak;
use srl_runner::events::Event;

pub(crate) fn start_render(ui: &AppWindow) {
    start_render_of(ui, None);
}

/// Renders the queue (`only`: that item alone), or stops the render going on.
pub(crate) fn start_render_of(ui: &AppWindow, only: Option<u64>) {
    if !stop_render(ui) {
        start_render_now(ui, only);
    }
}

/// Stops the render going on, if any (the app moves on at once; its thread closes the game). False: none.
pub(crate) fn stop_render(ui: &AppWindow) -> bool {
    let running = APP.with(|a| a.borrow_mut().render.take());
    if let Some(r) = running {
        r.stop();
        APP.with(|a| {
            for it in a.borrow_mut().items.iter_mut() {
                if it.state == State::Rendering {
                    it.state = State::Ready;
                    it.status = "stopped".into();
                    it.progress = 0.0;
                }
                for p in it.paths.iter_mut().filter(|p| matches!(p.render, Rendering::At(_))) {
                    p.render = Rendering::No;
                }
            }
        });
        refresh(ui);
        crate::editor::camera::render_event(ui, None);
        toast(ui, "Stopped");
        return true;
    }
    false
}

fn start_render_now(ui: &AppWindow, only: Option<u64>) {
    let batch: Vec<(usize, Item, Settings)> = APP.with(|a| {
        let a = a.borrow();
        a.items
            .iter()
            .enumerate()
            .filter(|(_, it)| matches!(it.state, State::Ready | State::Done))
            .filter(|(_, it)| only.map_or(!it.skip, |id| it.id == id))
            .map(|(i, it)| (i, it.clone(), effective(&a.defaults, &it.over, it.mask)))
            .collect()
    });
    if batch.is_empty() {
        toast(ui, "Nothing ready to render (only ticked rows render)");
        return;
    }
    let job = job_json(&batch, false);
    let targets = batch.iter().map(|(i, _, _)| Target::Item(*i)).collect();
    launch(ui, job, targets);
}

/// What a job of a render is for: a queue row's own video, or one of its camera paths (its number).
#[derive(Clone, Copy)]
enum Target {
    Item(usize),
    Path(usize, u32),
}

/// Camera path `no` of queue item `item`'s render job, and its row (None: nothing set up yet).
fn path_job_of(item: u64, no: u32) -> Option<(usize, serde_json::Value)> {
    APP.with(|a| {
        let a = a.borrow();
        let (i, it) = a.items.iter().enumerate().find(|(_, it)| it.id == item)?;
        let path = it.paths.iter().find(|p| p.no == no)?;
        let s = effective(&a.defaults, &it.over, it.mask);
        Some((i, super::path_job(i, it, &s, path)?))
    })
}

/// The video camera path `no` of queue item `item` would render to now.
pub(crate) fn path_output(item: u64, no: u32) -> Option<PathBuf> {
    path_job_of(item, no).map(|(_, j)| PathBuf::from(j["output"].as_str().unwrap_or_default()))
}

/// Renders camera path `no` of queue item `item` alone (over its own part), unless the queue is rendering;
/// `dir`: into this folder in place of the render folder.
pub(crate) fn start_render_of_path(ui: &AppWindow, item: u64, no: u32, dir: Option<PathBuf>) -> bool {
    if APP.with(|a| a.borrow().render.is_some()) {
        toast(ui, "The queue is rendering: try again when it's done");
        return false;
    }
    let Some((i, mut job)) = path_job_of(item, no) else {
        toast(ui, "Nothing to render yet: put a shot or slow motion on the timeline");
        return false;
    };
    if let Some(dir) = dir {
        let name = PathBuf::from(job["output"].as_str().unwrap_or_default()).file_name().map(|n| dir.join(n));
        if let Some(out) = name {
            job["output"] = out.to_string_lossy().into();
        }
    }
    let job = serde_json::json!({ "_about": "Written by the Source Render Lab app.", "jobs": [job] });
    launch(ui, job, vec![Target::Path(i, no)]);
    true
}

/// Runs the job file's jobs, one per target, their progress shown on the rows and camera paths.
fn launch(ui: &AppWindow, job: serde_json::Value, targets: Vec<Target>) {
    let file = out_dir().join("queue.json");
    let _ = std::fs::write(&file, serde_json::to_vec_pretty(&job).unwrap());
    let outputs: Vec<PathBuf> =
        job["jobs"].as_array().unwrap().iter().map(|j| PathBuf::from(j["output"].as_str().unwrap())).collect();
    let index: Vec<(Target, PathBuf)> = targets.into_iter().zip(outputs).collect();
    let weak = ui.as_weak();
    // The run's id: its events and end check it.
    let id = next_id();
    let (w1, w2, i1) = (weak.clone(), weak, index.clone());
    let on_event = move |e: Event| {
        let (weak, index) = (w1.clone(), i1.clone());
        let _ = slint::invoke_from_event_loop(move || {
            if is_current(id) {
                on_render_event(&weak, &index, e);
            }
        });
    };
    let on_end = move |r: Result<(), String>| {
        let _ = slint::invoke_from_event_loop(move || {
            if is_current(id) {
                render_ended(&w2, r.err());
            }
        });
    };
    let running = run_jobs(id, file, false, on_event, on_end);
    APP.with(|a| {
        let mut a = a.borrow_mut();
        for (t, out) in &index {
            match *t {
                Target::Item(i) => {
                    let it = &mut a.items[i];
                    it.state = State::Rendering;
                    it.progress = 0.0;
                    it.status = "Waiting".into();
                    it.output = Some(out.clone());
                }
                Target::Path(i, no) => {
                    if let Some(p) = a.items[i].paths.iter_mut().find(|p| p.no == no) {
                        p.render = Rendering::At(0.0);
                    }
                }
            }
        }
        a.render = Some(running);
    });
    refresh(ui);
}

/// Whether `id` is the render the queue shows (not one stopped before).
fn is_current(id: u64) -> bool {
    APP.with(|a| a.borrow().render.as_ref().is_some_and(|r| r.id == id))
}

/// What an event says of its job.
enum Up {
    Status(String),
    Progress(f32),
    Done(f64),
    /// The short message and its full story ("" none).
    Failed(String, String),
}

fn on_render_event(weak: &Weak<AppWindow>, index: &[(Target, PathBuf)], e: Event) {
    let job = match &e {
        Event::Checked { job, .. } | Event::JobStart { job, .. } | Event::Stage { job, .. } => Some(*job),
        Event::Progress { job, .. } => Some(*job),
        Event::JobDone(r) => Some(r.job),
        _ => None,
    };
    let up = match &e {
        Event::Checked { outcome: Err(err), .. } => {
            Some(Up::Failed(err.message.clone(), err.detail.clone().unwrap_or_default()))
        }
        Event::JobStart { .. } => Some(Up::Status("Starting the game".into())),
        Event::Stage { stage, .. } => Some(Up::Status(if *stage == "recording" {
            "Recording".to_string()
        } else {
            let mut c = stage.replace('_', " ");
            if let Some(f) = c.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            c
        })),
        Event::Progress { fraction, .. } => Some(Up::Progress(*fraction as f32)),
        Event::JobDone(r) => Some(match &r.outcome {
            Ok(_) => Up::Done(r.took.unwrap_or(0.0)),
            Err(f) => Up::Failed(f.error.message.clone(), f.error.detail.clone().unwrap_or_default()),
        }),
        _ => None,
    };
    let mut learn: Option<(usize, f64, f64, f64, f64)> = None;
    // A finished job: its item, camera path, and its video when it was made.
    let mut finished: Option<(u64, Option<u32>, Option<PathBuf>)> = None;
    APP.with(|a| {
        let mut a = a.borrow_mut();
        let (Some((target, out)), Some(up)) = (job.and_then(|n| index.get(n - 1)), up) else { return };
        if let Event::JobDone(r) = &e {
            if let (Some(rf), Some(rs)) = r.outcome.as_ref().map_or((None, None), |d| (d.record_fps, d.record_s)) {
                let d = r.outcome.as_ref().unwrap();
                let i = match *target {
                    Target::Item(i) | Target::Path(i, _) => i,
                };
                learn = Some((i, rf, rs, r.took.unwrap_or(0.0), d.frames as f64));
            }
        }
        match *target {
            Target::Item(i) => {
                let it = &mut a.items[i];
                match up {
                    Up::Status(s) => it.status = s,
                    Up::Progress(f) => {
                        it.progress = f;
                        it.status = format!("Recording · {:.0} %", f * 100.0);
                    }
                    Up::Done(took) => {
                        it.state = State::Done;
                        finished = Some((it.id, None, it.output.clone()));
                        it.progress = 1.0;
                        it.status = format!("Done in {took:.0} s");
                    }
                    Up::Failed(m, detail) => {
                        it.state = State::Failed;
                        it.status = m;
                        it.status_detail = detail;
                        finished = Some((it.id, None, None));
                    }
                }
            }
            Target::Path(i, no) => {
                let id = a.items[i].id;
                let Some(p) = a.items[i].paths.iter_mut().find(|p| p.no == no) else { return };
                match up {
                    Up::Status(_) => {}
                    Up::Progress(f) => p.render = Rendering::At(f),
                    Up::Done(_) => {
                        p.render = Rendering::No;
                        p.done = Some(out.clone());
                        finished = Some((id, Some(no), Some(out.clone())));
                    }
                    Up::Failed(m, _) => {
                        p.render = Rendering::Failed(m);
                        finished = Some((id, Some(no), None));
                    }
                }
            }
        }
        if let Some((i, rf, rs, took, frames)) = learn {
            let s = effective(&a.defaults, &a.items[i].over, a.items[i].mask);
            let game = a.items[i].game;
            a.speed.learn(game, &s, rf, rs, took, frames);
        }
    });
    if let Some(ui) = weak.upgrade() {
        refresh(&ui);
        if let Event::JobDone(_) = e {
            crate::editor::queue_changed(&ui);
            crate::saved::save_soon(&ui);
        }
        crate::editor::camera::render_event(&ui, finished);
        if let Event::Summary { ok, failed, .. } = e {
            if !index.iter().all(|(t, _)| matches!(t, Target::Path(..))) {
                toast(&ui, &format!("{ok} rendered, {failed} failed"));
            }
        }
    }
}

/// The run is over (finished, stopped, or the job file couldn't be used).
fn render_ended(weak: &Weak<AppWindow>, error: Option<String>) {
    APP.with(|a| {
        let mut a = a.borrow_mut();
        a.render = None;
        for it in a.items.iter_mut() {
            if it.state == State::Rendering {
                it.state = State::Ready;
                it.status = "not rendered".into();
                it.progress = 0.0;
            }
            for p in it.paths.iter_mut().filter(|p| matches!(p.render, Rendering::At(_))) {
                p.render = Rendering::No;
            }
        }
    });
    if let Some(ui) = weak.upgrade() {
        refresh(&ui);
        crate::editor::camera::render_event(&ui, None);
        if let Some(e) = error {
            toast(&ui, &format!("Couldn't start the renderer: {e}"));
        }
    }
}
