// What a run reports while it works: typed events for the app, and the same as JSON lines for --json.

use crate::error::RenderError;
use crate::game::profile::Profile;
use serde_json::{json, Value};
use std::path::PathBuf;

/// What the app needs to show a file: its kind, map and the clip's range in
/// the file's own units (seconds for a replay, ticks for a demo), plus the
/// whole file's length, so it can draw a timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct FileInfo {
    pub kind: InputKind,
    pub game: &'static Profile,
    pub map: String,
    pub tickrate: f64,
    pub length: f64,
    pub start: f64,
    pub end: f64,
    /// Demos: who recorded it ("SourceTV Demo" for SourceTV); Momentum replays: the player; a shavit
    /// replay in an older format: which, and what was worked out.
    pub recorder: Option<String>,
    /// SourceTV: the player followed.
    pub follow: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Replay,
    Demo,
}

impl InputKind {
    pub fn name(self) -> &'static str {
        match self {
            InputKind::Replay => "replay",
            InputKind::Demo => "demo",
        }
    }
}

/// A SourceTV demo's followed player.
#[derive(Clone, Debug, PartialEq)]
pub struct Follow {
    pub name: String,
    pub userid: i64,
    pub steamid: String,
}

/// One job's result, as the results file and job_done hold it.
#[derive(Clone, Debug)]
pub struct JobResult {
    pub job: usize,
    pub name: String,
    pub input: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub outcome: Result<Done, Failed>,
    /// "check" or "render".
    pub stage: &'static str,
    pub took: Option<f64>,
    pub log: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct Done {
    pub files: Vec<PathBuf>,
    pub frames: u64,
    pub seconds: f64,
    pub encoder: Option<String>,
    pub summary: String,
    pub warnings: Vec<String>,
    pub follow: Option<Follow>,
    /// How fast the recording itself ran (the capture layer's own count).
    pub record_s: Option<f64>,
    pub record_fps: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Failed {
    pub error: RenderError,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// A line for people (the command line's output).
    Line(String),
    /// The render's own messages (also in the job's .render.log).
    Say(String),
    Check {
        job: usize,
    },
    Checked {
        job: usize,
        outcome: Result<Checked, RenderError>,
    },
    JobStart {
        job: usize,
        index: usize,
        count: usize,
        output: PathBuf,
    },
    /// starting the game, setting up, waiting for the start, recording, finishing the file, done
    Stage {
        job: usize,
        stage: &'static str,
    },
    /// The part of the recording done (read from the growing wav, so exact in game time).
    Progress {
        job: usize,
        fraction: f64,
    },
    JobDone(Box<JobResult>),
    Summary {
        ok: usize,
        failed: usize,
        results_file: PathBuf,
        took: Option<f64>,
    },
}

#[derive(Clone, Debug)]
pub struct Checked {
    pub summary: String,
    pub frames: u64,
    pub seconds: f64,
    pub warnings: Vec<String>,
    pub info: FileInfo,
}

fn round(v: f64, places: i32) -> f64 {
    let m = 10f64.powi(places);
    (v * m).round() / m
}

impl FileInfo {
    pub fn to_json(&self) -> Value {
        let (unit, num) = match self.kind {
            InputKind::Replay => ("s", false),
            InputKind::Demo => ("tick", true),
        };
        // A demo's numbers are whole ticks; keep them whole in the JSON.
        let n = |v: f64| if num { json!(v as i64) } else { json!(v) };
        json!({
            "kind": self.kind.name(), "game": self.game.folder, "map": self.map, "unit": unit, "tickrate": n(self.tickrate),
            "length": n(self.length), "start": n(self.start), "end": n(self.end),
            "recorder": self.recorder, "follow": self.follow,
        })
    }
}

impl Follow {
    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "userid": self.userid, "steamid": self.steamid })
    }
}

impl JobResult {
    pub fn ok(&self) -> bool {
        self.outcome.is_ok()
    }

    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "job": self.job, "name": self.name, "input": self.input, "output": self.output,
            "ok": self.ok(), "stage": self.stage,
        });
        match &self.outcome {
            Ok(d) => {
                v["frames"] = json!(d.frames);
                v["seconds"] = json!(d.seconds);
                v["summary"] = json!(d.summary);
                v["warnings"] = json!(d.warnings);
                if self.stage == "render" {
                    v["files"] = json!(d.files);
                    v["encoder"] = json!(d.encoder);
                }
                if let Some(f) = &d.follow {
                    v["follow"] = f.to_json();
                }
                if let Some(s) = d.record_s {
                    v["record_s"] = json!(round(s, 2));
                    v["record_fps"] = json!(d.record_fps.map(|f| round(f, 1)));
                }
            }
            Err(f) => {
                v["error"] = json!(f.error.kind.code());
                v["message"] = json!(f.error.message);
                if let Some(d) = &f.error.detail {
                    v["detail"] = json!(d);
                }
            }
        }
        if let Some(t) = self.took {
            v["took"] = json!(round(t, 1));
        }
        if let Some(l) = &self.log {
            v["log"] = json!(l);
        }
        v
    }
}

impl Event {
    /// The --json form (docs/runner.md); None for lines meant for people.
    pub fn to_json(&self) -> Option<Value> {
        let v = match self {
            Event::Line(_) | Event::Say(_) => return None,
            Event::Check { job } => json!({ "event": "check", "job": job }),
            Event::Checked { job, outcome: Ok(c) } => json!({
                "event": "checked", "job": job, "ok": true, "summary": c.summary, "frames": c.frames,
                "seconds": c.seconds, "warnings": c.warnings, "info": c.info.to_json(),
            }),
            Event::Checked { job, outcome: Err(e) } => {
                let mut v = json!({
                    "event": "checked", "job": job, "ok": false, "error": e.kind.code(), "message": e.message,
                });
                if let Some(d) = &e.detail {
                    v["detail"] = json!(d);
                }
                if let Some(m) = &e.map {
                    v["map"] = json!(m);
                }
                if let Some(g) = e.game {
                    v["game"] = json!(g.folder);
                }
                v
            }
            Event::JobStart { job, index, count, output } => {
                json!({ "event": "job_start", "job": job, "index": index, "count": count, "output": output })
            }
            Event::Stage { job, stage } => json!({ "event": "stage", "job": job, "stage": stage }),
            Event::Progress { job, fraction } => {
                json!({ "event": "progress", "job": job, "fraction": round(*fraction, 3) })
            }
            Event::JobDone(r) => {
                let mut v = r.to_json();
                v["event"] = json!("job_done");
                v
            }
            Event::Summary { ok, failed, results_file, took } => {
                let mut v = json!({ "event": "summary", "ok": ok, "failed": failed, "results_file": results_file });
                if let Some(t) = took {
                    v["took"] = json!(round(*t, 1));
                }
                v
            }
        };
        Some(v)
    }
}
