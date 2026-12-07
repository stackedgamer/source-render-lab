// The job loop: check every job first, then render them in order, one game launch each, writing the results file.

use crate::demo;
use crate::error::{Kind, RenderError};
use crate::events::{Checked, Done, Event, Failed, InputKind, JobResult};
use crate::jobs::file::{load, Job};
use crate::replay;
use crate::replay::file::input_kind;
use crate::session::Session;
use crate::settings::Settings;
use crate::{Plan, Rendered};
use serde_json::json;
use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Check every job (files, maps, ranges, players) without rendering.
    pub check_only: bool,
    /// Render only these jobs (numbered from 1).
    pub only: Option<BTreeSet<usize>>,
}

/// How the run went: every job worked, or not.
pub struct Outcome {
    pub all_ok: bool,
    pub stopped: bool,
}

/// A path for people: relative to the current folder if it's under it.
fn rel(p: &Path) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|d| p.strip_prefix(d).ok().map(|r| r.display().to_string()))
        .unwrap_or_else(|| p.display().to_string())
}

/// The plan for a job, or why it can't be rendered.
pub fn check_job(s: &mut Session, job: &Job, settings: &Settings) -> Result<Plan, RenderError> {
    let bad = |m: &str| RenderError::new(Kind::BadJob, m);
    let (input, output) = (job.input.as_deref().unwrap(), job.output.as_deref().unwrap());
    settings.overlays.check().map_err(|e| bad(&format!("overlays: {e}")))?;
    if settings.camera.is_on() || settings.speed.is_on() {
        if !settings.clock {
            return Err(bad("camera and speed keys need the clock (\"clock\": true)"));
        }
        if crate::replay::file::is_momentum(input) {
            return Err(bad("camera and speed keys don't work in Momentum Mod yet"));
        }
    }
    let runners = job.race.len().max(1);
    if let Some(k) = settings.camera.keys.iter().map(|k| k.runner()).find(|&k| k >= runners) {
        return Err(bad(&format!(
            "a camera key follows runner {}, but there {} {runners}",
            k + 1,
            if runners == 1 { "is" } else { "are" }
        )));
    }
    if let Some(g) = settings.overlays.gap.as_ref().filter(|g| g.against > runners) {
        return Err(bad(&format!("the gap overlay is against runner {}, but there are {runners}", g.against)));
    }
    let shavit = matches!(input_kind(input)?, InputKind::Replay) && !crate::replay::file::is_momentum(input);
    if !job.race.is_empty() && !shavit {
        return Err(bad("\"replays\" are shavit replays (.replay) for now"));
    }
    if settings.trails.is_some() && !shavit {
        return Err(bad("\"trails\" are for shavit replays (.replay) for now"));
    }
    match input_kind(input)? {
        InputKind::Replay => {
            if job.player.as_deref().is_some_and(|p| !p.is_empty()) {
                return Err(bad("\"player\" is for SourceTV demos; a replay has one player"));
            }
            if crate::replay::file::is_momentum(input) {
                return Ok(Plan::Momentum(crate::momentum::render::prepare(
                    s, input, output, settings, job.start, job.end,
                )?));
            }
            let plan = replay::render::prepare(s, input, output, settings, job.start, job.end)?;
            Ok(Plan::Replay(replay::race::line_up(plan, &job.race, settings.ghost_alpha, &settings.race_start)?))
        }
        InputKind::Demo => {
            let tick = |k: &str, v: Option<f64>| -> Result<Option<i64>, RenderError> {
                match v {
                    Some(x) if x.fract() != 0.0 => {
                        Err(bad(&format!("\"{k}\" is a demo tick, a whole number (got {x})")))
                    }
                    v => Ok(v.map(|x| x as i64)),
                }
            };
            let (start, end) = (tick("start", job.start)?, tick("end", job.end)?);
            if settings.commands.iter().chain(&settings.demo_commands).any(|c| c.contains('"')) {
                return Err(bad(
                    "a demo's console commands can't hold double quotes (the demo script can't carry them)",
                ));
            }
            Ok(Plan::Demo(Box::new(demo::render::prepare(
                s,
                input,
                output,
                settings,
                start,
                end,
                job.player.as_deref(),
            )?)))
        }
    }
}

fn result(job: &Job, stage: &'static str, outcome: Result<Done, Failed>) -> JobResult {
    JobResult {
        job: job.n,
        name: job.name.clone(),
        input: job.input.clone(),
        output: job.output.clone(),
        outcome,
        stage,
        took: None,
        log: None,
    }
}

fn save(path: &Path, jobs_file: &Path, results: &[JobResult]) {
    let v = json!({
        "jobs_file": std::path::absolute(jobs_file).unwrap_or(jobs_file.to_path_buf()),
        "results": results.iter().map(JobResult::to_json).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(path, serde_json::to_string_pretty(&v).unwrap_or_default());
}

/// The recording's own speed, from the capture layer's last "done: N frames in S s".
fn record_speed(log: &str) -> Option<(f64, Option<f64>)> {
    let line = log.lines().rev().find_map(|l| l.split("[srl-capture] done: ").nth(1))?;
    let mut w = line.split_whitespace();
    let n: f64 = w.next()?.parse().ok()?;
    if w.next()? != "frames" || w.next()? != "in" {
        return None;
    }
    let secs: f64 = w.next()?.strip_suffix('s')?.parse().ok()?;
    Some((secs, (secs > 0.0).then(|| n / secs)))
}

/// Runs a job file. Err: the file itself can't be used (nothing was done).
/// Renders one checked job and writes its log, `<output>.render.log`: what the runner said, then the
/// game's console (the game's own log, `out/render.log`, never gets the runner's lines). Returns the
/// render's outcome and the log's path, if it could be written.
pub fn render_logged(
    s: &mut Session,
    n: usize,
    plan: &Plan,
    settings: &Settings,
    output: &Path,
) -> (Result<Rendered, RenderError>, Option<PathBuf>) {
    let game_log = s.lab.out_dir().join("render.log");
    let mut settings = settings.clone();
    if matches!(plan, Plan::Momentum(_)) {
        // Its check said so (momentum::render::NO_WEATHER); no grid, no spare frame.
        settings.look.weather = Default::default();
    }
    let settings = &settings.for_render();
    let started = std::time::SystemTime::now();
    s.start_job(n, plan.seconds());
    let rendered = catch_unwind(AssertUnwindSafe(|| plan.render(s, settings, &game_log))).unwrap_or_else(|panic| {
        plan.remove_partial();
        let msg = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|m| m.to_string()))
            .unwrap_or_else(|| "a bug in the runner".into());
        Err(RenderError::new(Kind::Internal, msg))
    });
    let lines = s.end_job();
    let log_path = output.with_extension("render.log");
    let mut text: String = lines.iter().map(|l| format!("render: {l}\n")).collect();
    let fresh = std::fs::metadata(&game_log).and_then(|m| m.modified()).is_ok_and(|m| m >= started);
    if fresh {
        text += "\n--- the game's console ---\n";
        text += &String::from_utf8_lossy(&std::fs::read(&game_log).unwrap_or_default());
    }
    let written = std::fs::create_dir_all(log_path.parent().unwrap_or(Path::new(".")))
        .and_then(|_| std::fs::write(&log_path, text))
        .is_ok();
    (rendered, written.then_some(log_path))
}

pub fn run(s: &mut Session, path: &Path, opts: &Options) -> Result<Outcome, String> {
    let (_, jobs) = load(path)?;
    let results_path = std::path::absolute(path).unwrap_or(path.to_path_buf()).with_extension("results.json");
    let wanted = |n: usize| opts.only.as_ref().is_none_or(|o| o.contains(&n));
    let mut results: Vec<JobResult> = vec![];
    let mut kept: Vec<serde_json::Value> = vec![];
    if let Some(only) = &opts.only {
        // --only: keep the earlier results of the other jobs.
        if let Ok(text) = std::fs::read_to_string(&results_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                kept = v["results"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter(|r| r["job"].as_u64().is_some_and(|n| !only.contains(&(n as usize))))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
            }
        }
    }
    let save_all = |results: &mut Vec<JobResult>| {
        results.sort_by_key(|r| r.job);
        if kept.is_empty() {
            save(&results_path, path, results);
        } else {
            let mut all: Vec<serde_json::Value> = kept.clone();
            all.extend(results.iter().map(JobResult::to_json));
            all.sort_by_key(|r| r["job"].as_u64());
            let v = json!({ "jobs_file": std::path::absolute(path).unwrap_or(path.to_path_buf()), "results": all });
            let _ = std::fs::write(&results_path, serde_json::to_string_pretty(&v).unwrap_or_default());
        }
    };
    let t_all = Instant::now();

    // 1. Check every job first.
    s.line(format!("Checking {} job{} in {}", jobs.len(), if jobs.len() == 1 { "" } else { "s" }, path.display()));
    let mut planned: Vec<(&Job, Settings, Plan)> = vec![];
    let mut outputs: BTreeSet<String> = BTreeSet::new();
    for job in jobs.iter().filter(|j| wanted(j.n)) {
        s.emit(Event::Check { job: job.n });
        let checked = (|| {
            let settings = job.settings.clone().map_err(|e| RenderError::new(Kind::BadJob, e))?;
            let out = job.output.as_ref().unwrap().display().to_string();
            let key = if cfg!(windows) { out.to_lowercase() } else { out };
            if !outputs.insert(key) {
                return Err(RenderError::new(Kind::BadJob, "another job writes the same output file"));
            }
            let plan = check_job(s, job, &settings)?;
            Ok((settings, plan))
        })();
        match checked {
            Ok((settings, plan)) => {
                for w in plan.warnings() {
                    s.line(format!("  [{}] note: {w}", job.n));
                }
                s.line(format!(
                    "  [{}] {}: {} -> {}",
                    job.n,
                    job.label(),
                    plan.what(),
                    rel(job.output.as_ref().unwrap())
                ));
                s.emit(Event::Checked {
                    job: job.n,
                    outcome: Ok(Checked {
                        summary: plan.what(),
                        frames: plan.frames(),
                        seconds: plan.seconds(),
                        warnings: plan.warnings(),
                        info: plan.info(),
                    }),
                });
                planned.push((job, settings, plan));
            }
            Err(e) => {
                s.line(format!("  [{}] {}: ERROR: {}", job.n, job.label(), e.message));
                results.push(result(job, "check", Err(Failed { error: e.clone() })));
                s.emit(Event::Checked { job: job.n, outcome: Err(e) });
            }
        }
        if s.stopped() {
            return Ok(Outcome { all_ok: false, stopped: true });
        }
    }

    if opts.check_only {
        for (job, _, plan) in &planned {
            let done = Done {
                frames: plan.frames(),
                seconds: plan.seconds(),
                summary: plan.what(),
                warnings: plan.warnings(),
                ..Default::default()
            };
            results.push(result(job, "check", Ok(done)));
        }
        save_all(&mut results);
        let ok = results.iter().filter(|r| r.ok()).count();
        s.line(format!("{} of {} jobs ready to render", planned.len(), results.len()));
        s.emit(Event::Summary { ok, failed: results.len() - ok, results_file: results_path, took: None });
        return Ok(Outcome { all_ok: ok == results.len(), stopped: false });
    }

    // 2. Render them in order, one game launch each.
    let count = planned.len();
    for (k, (job, settings, plan)) in planned.iter().enumerate() {
        let output = job.output.clone().unwrap();
        s.line("");
        s.line(format!("=== Job {} ({} of {count} to render): {} -> {}", job.n, k + 1, job.label(), rel(&output)));
        s.emit(Event::JobStart { job: job.n, index: k + 1, count, output: output.clone() });
        let game_log = s.lab.out_dir().join("render.log");
        let t0 = Instant::now();
        let (rendered, log) = render_logged(s, job.n, plan, settings, &output);
        let took = t0.elapsed().as_secs_f64();
        let mut res = match rendered {
            Ok(r) => {
                let record = std::fs::read(&game_log).ok().and_then(|b| record_speed(&String::from_utf8_lossy(&b)));
                let done = Done {
                    files: r.files,
                    frames: r.frames,
                    seconds: plan.seconds(),
                    encoder: r.encoder,
                    summary: plan.what(),
                    warnings: plan.warnings(),
                    follow: plan.follow(),
                    record_s: record.map(|r| r.0),
                    record_fps: record.and_then(|r| r.1),
                };
                result(job, "render", Ok(done))
            }
            Err(e) => result(job, "render", Err(Failed { error: e })),
        };
        res.took = Some(took);
        let stopped = res.outcome.as_ref().is_err_and(|f| f.error.kind == Kind::Stopped);
        res.log = log;
        match &res.outcome {
            Ok(d) => s.line(format!(
                "=== Job {} done in {:.0} s: {}",
                job.n,
                took,
                d.files.first().map(|f| rel(f)).unwrap_or_default()
            )),
            Err(f) => s.line(format!("=== Job {} FAILED ({}): {}", job.n, f.error.kind.code(), f.error.message)),
        }
        results.push(res.clone());
        save_all(&mut results);
        s.emit(Event::JobDone(Box::new(res)));
        if stopped {
            return Ok(Outcome { all_ok: false, stopped: true });
        }
    }

    // 3. The summary (of the jobs this run did).
    let ok = results.iter().filter(|r| r.ok()).count();
    s.line("");
    s.line(format!(
        "Summary: {ok} of {} jobs rendered in {:.0} s (results: {})",
        results.len(),
        t_all.elapsed().as_secs_f64(),
        rel(&results_path)
    ));
    for r in &results {
        let name = if r.name.is_empty() {
            r.input.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or("?".into())
        } else {
            r.name.clone()
        };
        match &r.outcome {
            Ok(d) => s.line(format!(
                "  {:>2}  ok      {name}: {} ({} frames, {:.0} s)",
                r.job,
                d.files.first().map(|f| rel(f)).unwrap_or_default(),
                d.frames,
                r.took.unwrap_or(0.0)
            )),
            Err(f) => s.line(format!("  {:>2}  FAILED  {name}: {}: {}", r.job, f.error.kind.code(), f.error.message)),
        }
    }
    s.emit(Event::Summary {
        ok,
        failed: results.len() - ok,
        results_file: results_path,
        took: Some(t_all.elapsed().as_secs_f64()),
    });
    Ok(Outcome { all_ok: ok == results.len(), stopped: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_recording_speed() {
        let log = "x\n[srl-capture] done: 360 frames in 12.5s (28.8 fps)\n";
        assert_eq!(record_speed(log), Some((12.5, Some(28.8))));
        assert_eq!(record_speed("nothing"), None);
    }

    #[test]
    fn results_path_and_rel() {
        let p = std::path::PathBuf::from("/a/jobs/x.json");
        assert_eq!(p.with_extension("results.json"), std::path::PathBuf::from("/a/jobs/x.results.json"));
    }
}
