// Reading a job file: the defaults and each job's input, output, range, player and settings, checked once here.

use crate::replay::race::Runner;
use crate::settings::Settings;
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

/// A job's own keys; everything else in a job is a setting.
pub const JOB_KEYS: &[&str] = &["input", "replays", "output", "start", "end", "player", "name"];

const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "mov"];

#[derive(Clone, Debug)]
pub struct Job {
    /// Numbered from 1.
    pub n: usize,
    pub name: String,
    pub input: Option<PathBuf>,
    /// A race (`replays`): every runner, the first (the input) followed; empty for one input.
    pub race: Vec<Runner>,
    pub output: Option<PathBuf>,
    /// Seconds into a replay, or demo ticks.
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// SourceTV: a name, user id or Steam ID.
    pub player: Option<String>,
    /// The job's settings, or why the job can't be read (for people, no "job N:").
    pub settings: Result<Settings, String>,
}

impl Job {
    /// The name, else the input's file name.
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        self.input
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "?".into())
    }
}

/// a/b/../c -> a/c, without touching the disk (as os.path.normpath).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn resolve(base: &Path, p: &str) -> PathBuf {
    let p = match p.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)).unwrap_or(PathBuf::from(p)),
        None => PathBuf::from(p),
    };
    normalize(&base.join(p))
}

fn apply(s: &mut Settings, changes: &Map<String, Value>) -> Result<(), String> {
    for (k, v) in changes {
        if k.starts_with('_') || JOB_KEYS.contains(&k.as_str()) {
            continue;
        }
        s.set(k, v)?;
    }
    Ok(())
}

/// The job file's defaults and jobs. Err: the whole file can't be used.
pub fn load(path: &Path) -> Result<(Settings, Vec<Job>), String> {
    let p = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("can't read {p}: {e}"))?;
    // Windows PowerShell 5 writes UTF-8 with a byte order mark, which JSON doesn't allow.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let data: Value = serde_json::from_str(text).map_err(|e| format!("{p} isn't valid JSON: {e}"))?;
    let Some(obj) = data.as_object().filter(|o| o.get("jobs").is_some_and(Value::is_array)) else {
        return Err(format!("{p} needs a \"jobs\" list (and optionally \"defaults\")"));
    };
    if let Some(k) = obj.keys().find(|k| !k.starts_with('_') && *k != "defaults" && *k != "jobs") {
        return Err(format!("unknown top-level key \"{k}\" (only \"defaults\" and \"jobs\")"));
    }
    let list = obj["jobs"].as_array().unwrap();
    if list.is_empty() {
        return Err("the job list is empty".into());
    }
    let mut defaults = Settings::default();
    match obj.get("defaults") {
        None | Some(Value::Null) => {}
        Some(Value::Object(d)) => apply(&mut defaults, d).map_err(|e| format!("defaults: {e}"))?,
        Some(_) => return Err("\"defaults\" should be an object of settings".into()),
    }
    let base = std::path::absolute(path).unwrap_or(path.to_path_buf());
    let base = base.parent().unwrap_or(Path::new("."));
    let jobs = list.iter().enumerate().map(|(i, j)| read_job(i + 1, j, &defaults, base)).collect();
    Ok((defaults, jobs))
}

/// `replays`: each a path, or {"file", "offset" (ms), "colour" ("#rrggbb"), "alpha" (0-255), "name" (its name tag)}.
fn read_runners(v: &Value, base: &Path) -> Result<Vec<Runner>, String> {
    let list = v
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or("\"replays\" should be a list of replay files (the first is followed)")?;
    let path = |v: &Value| v.as_str().filter(|s| !s.trim().is_empty()).map(|s| resolve(base, s));
    list.iter()
        .enumerate()
        .map(|(i, r)| {
            let n = i + 1;
            if let Some(file) = path(r) {
                return Ok(Runner::new(file));
            }
            let o = r.as_object().ok_or(format!("replay {n} should be a file path or an object with \"file\""))?;
            if let Some(k) = o.keys().find(|k| !k.starts_with('_') && !RUNNER_KEYS.contains(&k.as_str())) {
                return Err(format!("replay {n}: unknown key \"{k}\" (only {})", RUNNER_KEYS.join(", ")));
            }
            let mut runner = Runner::new(o.get("file").and_then(path).ok_or(format!("replay {n} needs \"file\""))?);
            if let Some(x) = o.get("offset") {
                runner.offset_ms = x
                    .as_f64()
                    .filter(|x| x.abs() <= 60_000.0)
                    .ok_or(format!("replay {n}: \"offset\" is ms, -60000 to 60000"))?;
            }
            if let Some(c) = o.get("colour") {
                runner.colour = Some(
                    c.as_str()
                        .and_then(crate::replay::race::parse_colour)
                        .ok_or(format!("replay {n}: \"colour\" is \"#rrggbb\""))?,
                );
            }
            if let Some(a) = o.get("alpha") {
                let a = a
                    .as_u64()
                    .filter(|a| *a <= 255)
                    .ok_or(format!("replay {n}: \"alpha\" is 0 (unseen) to 255 (solid)"))?;
                runner.alpha = Some(a as u8);
            }
            if let Some(v) = o.get("name") {
                let text = v.as_str().map(str::trim).filter(|t| t.chars().count() <= 64);
                runner.name =
                    Some(text.ok_or(format!("replay {n}: \"name\" is text, up to 64 characters"))?.to_string());
            }
            Ok(runner)
        })
        .collect()
}

/// A runner's own keys in `replays`.
const RUNNER_KEYS: &[&str] = &["file", "offset", "colour", "alpha", "name"];

/// A job's start, end, player and settings.
type Parsed = (Option<f64>, Option<f64>, Option<String>, Settings);

fn read_job(n: usize, j: &Value, defaults: &Settings, base: &Path) -> Job {
    let mut job = Job {
        n,
        name: String::new(),
        input: None,
        race: Vec::new(),
        output: None,
        start: None,
        end: None,
        player: None,
        settings: Ok(defaults.clone()),
    };
    let Some(o) = j.as_object() else {
        job.settings = Err("should be an object with \"input\" and \"output\"".into());
        return job;
    };
    job.name = match o.get("name") {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => String::new(),
        Some(v) => v.to_string(),
    };
    // Paths as given, so a failed job still shows them.
    let path = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(|s| resolve(base, s));
    job.input = path("input");
    job.output = path("output");
    // `replays`: several runs played together, the first followed (`replays.md`).
    let replays: Option<Result<Vec<Runner>, String>> = o.get("replays").map(|r| read_runners(r, base));
    if let Some(Ok(list)) = &replays {
        if job.input.is_none() {
            job.input = list.first().map(|r| r.file.clone());
        }
        job.race = if list.len() > 1 { list.clone() } else { Vec::new() };
    }
    let has_input = job.input.is_some();
    let check = || -> Result<Parsed, String> {
        if let Some(r) = &replays {
            r.clone()?;
            if o.contains_key("input") {
                return Err("a job has \"input\" or \"replays\", not both".into());
            }
        }
        if !has_input {
            return Err("needs \"input\" (a file path) or \"replays\" (a list)".into());
        }
        if path("output").is_none() {
            return Err("needs \"output\" (a file path)".into());
        }
        let num = |k: &str| -> Result<Option<f64>, String> {
            match o.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Number(x)) if x.as_f64().is_some_and(|v| v >= 0.0) => Ok(x.as_f64()),
                _ => Err(format!("\"{k}\" should be a number (seconds for a replay, ticks for a demo)")),
            }
        };
        let (start, end) = (num("start")?, num("end")?);
        let player = match o.get("player") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(x)) if x.is_i64() => Some(x.to_string()),
            _ => return Err("\"player\" should be a name, user id or Steam ID".into()),
        };
        let mut s = defaults.clone();
        apply(&mut s, o)?;
        let out = path("output").unwrap();
        let ext = out.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !s.hash && !VIDEO_EXTS.contains(&ext.as_str()) {
            return Err("the output should end in .mkv, .mp4 or .mov".into());
        }
        if s.bit_depth == 10 && !crate::game::encoder::ten_bit_choice(&s.encoder) {
            return Err(format!("10-bit video needs an HEVC encoder (\"encoder\" is \"{}\")", s.encoder));
        }
        Ok((start, end, player, s))
    };
    match check() {
        Ok((start, end, player, s)) => {
            job.start = start;
            job.end = end;
            job.player = player;
            job.settings = Ok(s);
        }
        Err(e) => job.settings = Err(e),
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_relative_to_the_file() {
        assert_eq!(normalize(Path::new("/a/jobs/../data/x.replay")), PathBuf::from("/a/data/x.replay"));
        assert_eq!(resolve(Path::new("/a/jobs"), "/abs/y.dem"), PathBuf::from("/abs/y.dem"));
    }

    #[test]
    fn a_byte_order_mark_is_skipped() {
        let dir = std::env::temp_dir().join(format!("srl-bom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("j.json");
        std::fs::write(&file, "\u{feff}{\"jobs\": [{\"input\": \"a.replay\", \"output\": \"b.mkv\"}]}").unwrap();
        let loaded = load(&file);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded.unwrap().1.len(), 1);
    }

    #[test]
    fn bad_jobs_keep_their_paths() {
        let d = Settings::default();
        let j = read_job(2, &serde_json::json!({"input": "a.replay", "output": "b.avi"}), &d, Path::new("/x"));
        assert_eq!(j.input, Some(PathBuf::from("/x/a.replay")));
        assert!(j.settings.unwrap_err().contains(".mkv"));
        let j = read_job(3, &serde_json::json!({"input": "a", "output": "b.mkv", "fsp": 30}), &d, Path::new("/x"));
        assert!(j.settings.unwrap_err().contains("did you mean \"fps\""));
    }

    #[test]
    fn replays_the_first_followed() {
        let d = Settings::default();
        let j = read_job(
            1,
            &serde_json::json!({"replays": ["a.replay", "b.replay"], "output": "c.mkv"}),
            &d,
            Path::new("/x"),
        );
        assert!(j.settings.is_ok());
        assert_eq!(j.input, Some(PathBuf::from("/x/a.replay")));
        let files: Vec<PathBuf> = j.race.iter().map(|r| r.file.clone()).collect();
        assert_eq!(files, vec![PathBuf::from("/x/a.replay"), PathBuf::from("/x/b.replay")]);
        let both = serde_json::json!({"input": "a.replay", "replays": ["b.replay"], "output": "c.mkv"});
        assert!(read_job(2, &both, &d, Path::new("/x")).settings.unwrap_err().contains("not both"));
        let empty = serde_json::json!({"replays": [], "output": "c.mkv"});
        assert!(read_job(3, &empty, &d, Path::new("/x")).settings.is_err());
    }

    #[test]
    fn runners_with_offset_colour_and_alpha() {
        let d = Settings::default();
        let job = serde_json::json!({"replays": ["a.replay",
            {"file": "b.replay", "offset": -120, "colour": "#ff8000", "alpha": 60, "name": " Run 2751 "}], "output": "c.mkv"});
        let j = read_job(1, &job, &d, Path::new("/x"));
        assert!(j.settings.is_ok());
        assert_eq!(
            j.race[1],
            Runner {
                file: PathBuf::from("/x/b.replay"),
                offset_ms: -120.0,
                colour: Some([255, 128, 0]),
                alpha: Some(60),
                name: Some("Run 2751".into()),
            }
        );
        for (bad, says) in [
            (serde_json::json!({"file": "b.replay", "colour": "orange"}), "colour"),
            (serde_json::json!({"file": "b.replay", "alpha": 300}), "alpha"),
            (serde_json::json!({"file": "b.replay", "ofset": 1}), "unknown key"),
            (serde_json::json!({"offset": 1}), "needs \"file\""),
        ] {
            let job = serde_json::json!({"replays": ["a.replay", bad], "output": "c.mkv"});
            assert!(read_job(2, &job, &d, Path::new("/x")).settings.unwrap_err().contains(says));
        }
    }
}
