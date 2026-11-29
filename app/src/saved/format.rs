// The saved file: your defaults and the queue, in the job file's shape and words (decisions/0017); settings in fields.rs.

use super::fields::{read_settings, settings_json};
use crate::editor::camera::{CameraPath, Shots};
use crate::overview::Follow;
use crate::Settings;
use serde_json::{json, Map, Value};
use srl_runner::camera::{Camera, Speed};
use std::path::PathBuf;

/// The format written now; a file from a newer app is not read (`read`).
pub(crate) const VERSION: u64 = 1;

/// A queue item as saved: the file, its part, whom it follows, and what it changed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedJob {
    pub(crate) input: PathBuf,
    pub(crate) name: String,
    /// For the row while the file is checked again (or is gone).
    pub(crate) map: String,
    /// Seconds for a replay, ticks for a demo, as in a job file.
    pub(crate) range: Option<(f64, f64)>,
    pub(crate) follow: Option<Follow>,
    /// The finished video, when it was rendered.
    pub(crate) done: Option<PathBuf>,
    /// Its camera paths, each with its camera and speed keys as a job file has them.
    pub(crate) paths: Vec<CameraPath>,
    /// Unticked: left out when the queue renders.
    pub(crate) skip: bool,
    pub(crate) over: Settings,
    pub(crate) mask: u64,
    /// A race: its runners as listed (empty: one replay, `input`), and which is followed (`input` is its file).
    pub(crate) race: Vec<SavedRunner>,
    pub(crate) followed: usize,
}

/// A race's runner as saved: its file, its offset by hand (ms) and its colour.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedRunner {
    pub(crate) file: PathBuf,
    pub(crate) offset_ms: f64,
    pub(crate) colour: [u8; 3],
    /// Renamed by hand.
    pub(crate) name: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saved {
    pub(crate) defaults: Settings,
    pub(crate) jobs: Vec<SavedJob>,
    pub(crate) selected: Option<usize>,
}

/// The whole file's contents.
pub(crate) fn write(saved: &Saved) -> Value {
    let jobs: Vec<Value> = saved
        .jobs
        .iter()
        .map(|j| {
            let mut m = Map::new();
            m.insert("input".into(), j.input.to_string_lossy().into());
            m.insert("name".into(), j.name.clone().into());
            m.insert("map".into(), j.map.clone().into());
            if let Some((s, e)) = j.range {
                m.insert("start".into(), s.into());
                m.insert("end".into(), e.into());
            }
            if let Some(f) = &j.follow {
                m.insert("player".into(), f.key.clone().into());
                m.insert("player_name".into(), f.name.clone().into());
            }
            if let Some(d) = &j.done {
                m.insert("done".into(), d.to_string_lossy().into());
            }
            if !j.paths.is_empty() {
                m.insert("camera_paths".into(), j.paths.iter().map(write_path).collect::<Vec<_>>().into());
            }
            if j.skip {
                m.insert("skip".into(), true.into());
            }
            if !j.race.is_empty() {
                let list: Vec<Value> = j
                    .race
                    .iter()
                    .map(|r| {
                        let [red, green, blue] = r.colour;
                        let mut v = json!({ "file": r.file, "offset": r.offset_ms, "colour": format!("#{red:02x}{green:02x}{blue:02x}") });
                        if let Some(n) = &r.name {
                            v["name"] = n.as_str().into();
                        }
                        v
                    })
                    .collect();
                m.insert("replays".into(), list.into());
                m.insert("followed".into(), j.followed.into());
            }
            m.extend(settings_json(&j.over, j.mask));
            Value::Object(m)
        })
        .collect();
    json!({
        "_about": "Source Render Lab's saved defaults and queue; written by the app (docs/app.md).",
        "version": VERSION,
        "selected": saved.selected,
        "defaults": settings_json(&saved.defaults, u64::MAX),
        "jobs": jobs,
    })
}

fn write_path(p: &CameraPath) -> Value {
    let mut m = Map::new();
    m.insert("no".into(), p.no.into());
    if p.keys.camera.is_on() {
        m.insert("camera".into(), p.keys.camera.to_json());
    }
    if p.keys.speed.is_on() {
        m.insert("speed".into(), p.keys.speed.to_json());
    }
    if p.whole {
        m.insert("whole".into(), true.into());
    }
    if let Some(d) = &p.done {
        m.insert("done".into(), d.to_string_lossy().into());
    }
    Value::Object(m)
}

/// A job's (or a camera path's) camera and speed keys.
fn read_keys(o: &Map<String, Value>, problems: &mut Vec<String>) -> Shots {
    let mut shots = Shots::default();
    if let Some(v) = o.get("camera") {
        match Camera::from_json(v) {
            Ok(c) => shots.camera = c,
            Err(e) => problems.push(format!("its camera keys: {e}")),
        }
    }
    if let Some(v) = o.get("speed") {
        match Speed::from_json(v) {
            Ok(s) => shots.speed = s,
            Err(e) => problems.push(format!("its speed keys: {e}")),
        }
    }
    shots
}

/// Reads what it can: anything that can't be used is left out and said in the
/// list (empty: all of it was read). A file from a newer app is not read at all.
pub(crate) fn read(text: &str, fallback: &Settings) -> (Saved, Vec<String>) {
    let mut problems = vec![];
    let mut saved = Saved { defaults: fallback.clone(), jobs: vec![], selected: None };
    let data: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return (saved, vec![format!("not valid JSON: {e}")]),
    };
    let Some(top) = data.as_object() else { return (saved, vec!["not a JSON object".into()]) };
    match top.get("version").map(Value::as_u64) {
        None => problems.push("no \"version\"; read as version 1".into()),
        Some(Some(v)) if v <= VERSION => {}
        Some(v) => return (saved, vec![format!("version {v:?} is from a newer app (this one reads {VERSION})")]),
    }
    match top.get("defaults") {
        Some(Value::Object(d)) => saved.defaults = read_settings(d, fallback, &mut problems).0,
        None => {}
        Some(_) => problems.push("\"defaults\" isn't an object".into()),
    }
    let list = match top.get("jobs") {
        Some(Value::Array(l)) => l.as_slice(),
        None => &[],
        Some(_) => {
            problems.push("\"jobs\" isn't a list".into());
            &[]
        }
    };
    for (n, j) in list.iter().enumerate() {
        let mut p = vec![];
        if let Some(job) = read_job(j, &saved.defaults, &mut p) {
            saved.jobs.push(job);
        }
        problems.extend(p.into_iter().map(|e| format!("job {}: {e}", n + 1)));
    }
    saved.selected = top.get("selected").and_then(Value::as_u64).map(|i| i as usize).filter(|&i| i < saved.jobs.len());
    (saved, problems)
}

/// One job; None when it has no input to queue.
fn read_job(j: &Value, defaults: &Settings, problems: &mut Vec<String>) -> Option<SavedJob> {
    let Some(o) = j.as_object() else {
        problems.push("isn't an object".into());
        return None;
    };
    let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let Some(input) = text("input").map(PathBuf::from) else {
        problems.push("has no \"input\" file".into());
        return None;
    };
    let range = match (o.get("start").and_then(Value::as_f64), o.get("end").and_then(Value::as_f64)) {
        (Some(s), Some(e)) if 0.0 <= s && s < e => Some((s, e)),
        (None, None) => None,
        _ => {
            problems.push("its \"start\" and \"end\" aren't a part of the file".into());
            None
        }
    };
    let follow =
        text("player").map(|key| Follow { key: key.to_string(), name: text("player_name").unwrap_or(key).to_string() });
    let (over, mask) = read_settings(o, defaults, problems);
    let mut done = text("done").map(PathBuf::from);
    let mut paths = vec![];
    for (n, p) in o.get("camera_paths").and_then(Value::as_array).map_or(&[][..], |l| l.as_slice()).iter().enumerate() {
        let Some(p) = p.as_object() else {
            problems.push(format!("its camera path {} isn't an object", n + 1));
            continue;
        };
        let no = p.get("no").and_then(Value::as_u64).map_or(crate::editor::camera::next_no(&paths), |n| n as u32);
        let mut path = CameraPath::new(no);
        path.keys = read_keys(p, problems);
        path.whole = p.get("whole").and_then(Value::as_bool).unwrap_or(false);
        path.done = p.get("done").and_then(Value::as_str).map(PathBuf::from);
        paths.push(path);
    }
    // Saved before camera paths: the job's own keys are its path #1, over its whole part, with the
    // video made with them.
    let old = read_keys(o, problems);
    if old.camera.is_on() || old.speed.is_on() {
        let made = done.as_ref().is_some_and(|d| d.to_string_lossy().contains("-camera-"));
        paths.insert(
            0,
            CameraPath { keys: old, whole: true, done: if made { done.take() } else { None }, ..CameraPath::new(1) },
        );
    }
    let mut race = vec![];
    for (n, r) in o.get("replays").and_then(Value::as_array).map_or(&[][..], |l| l.as_slice()).iter().enumerate() {
        let file = r.get("file").and_then(Value::as_str).filter(|f| !f.trim().is_empty());
        let colour = r.get("colour").and_then(Value::as_str).and_then(srl_runner::replay::race::parse_colour);
        match (file, colour) {
            (Some(f), Some(c)) => race.push(SavedRunner {
                file: f.into(),
                offset_ms: r.get("offset").and_then(Value::as_f64).unwrap_or(0.0).clamp(-60_000.0, 60_000.0),
                colour: c,
                name: r
                    .get("name")
                    .and_then(Value::as_str)
                    .map(crate::queue::race::clean_name)
                    .filter(|n| !n.is_empty()),
            }),
            _ => problems.push(format!("its race's runner {} has no file or colour", n + 1)),
        }
    }
    let followed = o.get("followed").and_then(Value::as_u64).unwrap_or(0) as usize;
    if race.len() < 2 {
        race.clear();
    }
    Some(SavedJob {
        followed: followed.min(race.len().saturating_sub(1)),
        name: text("name")
            .map(str::to_string)
            .unwrap_or_else(|| input.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        map: text("map").unwrap_or("…").to_string(),
        input,
        range,
        follow,
        done,
        paths,
        skip: o.get("skip").and_then(Value::as_bool).unwrap_or(false),
        over,
        mask,
        race,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::default_settings;

    fn sample() -> Saved {
        let mut d = default_settings();
        d.exposure = 0.5;
        d.width = 2560;
        d.height = 1440;
        d.speed.on = true;
        d.speed.style = 1;
        d.speed.color = slint::Color::from_rgb_u8(0xf0, 0xa6, 0x3a);
        d.speed.x = 0.3;
        let mut over = d.clone();
        over.blur_on = false;
        over.samples = 32;
        over.timer.on = true;
        over.timer.backdrop = 2;
        over.edges = 2;
        over.hdr = false;
        let stv = SavedJob {
            input: "/data/demos/culture-stv.dem".into(),
            name: "culture-stv".into(),
            map: "bhop_culture".into(),
            range: Some((99500.0, 101000.0)),
            follow: Some(Follow { key: "STEAM_1:0:123".into(), name: "Player^".into() }),
            done: None,
            paths: vec![],
            skip: true,
            over,
            mask: 1 | 1 << 1 | 1 << 12 | 1 << 14 | 1 << 17,
            race: vec![],
            followed: 0,
        };
        let replay = SavedJob {
            input: "/data/run3075.replay".into(),
            name: "edibles".into(),
            map: "bhop_edibles".into(),
            range: Some((1.5, 9.25)),
            follow: None,
            done: Some("/out/app/1-edibles.mkv".into()),
            paths: vec![
                CameraPath {
                    keys: Shots {
                        camera: Camera::from_json(
                            &json!([{"t": 0, "preset": "first_person"}, {"t": 2, "preset": "orbit"}]),
                        )
                        .unwrap(),
                        speed: Speed::from_json(&json!([{"t": 1, "speed": 1}, {"t": 2, "speed": 0.3}])).unwrap(),
                    },
                    whole: true,
                    done: Some("/out/app/1-edibles-camera-3fa9c1.mkv".into()),
                    ..CameraPath::new(1)
                },
                CameraPath::new(3),
            ],
            skip: false,
            over: d.clone(),
            mask: 0,
            race: vec![],
            followed: 0,
        };
        let race = SavedJob {
            input: "/data/b.replay".into(),
            name: "Race of 2".into(),
            map: "bhop_fury".into(),
            range: Some((0.5, 7.5)),
            follow: None,
            done: None,
            paths: vec![],
            skip: false,
            over: d.clone(),
            mask: 0,
            race: vec![
                SavedRunner { file: "/data/a.replay".into(), offset_ms: -40.5, colour: [255, 70, 70], name: None },
                SavedRunner {
                    file: "/data/b.replay".into(),
                    offset_ms: 0.0,
                    colour: [80, 230, 100],
                    name: Some("shift".into()),
                },
            ],
            followed: 1,
        };
        Saved { defaults: d, jobs: vec![replay, stv, race], selected: Some(1) }
    }

    #[test]
    fn round_trip() {
        let s = sample();
        let text = serde_json::to_string_pretty(&write(&s)).unwrap();
        let (back, problems) = read(&text, &default_settings());
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(back, s);
        // Only what a video changed is written into its job.
        let v = write(&s);
        assert!(v["jobs"][0].get("exposure").is_none());
        assert_eq!(v["jobs"][1]["antialias"], 8);
        assert_eq!(v["jobs"][1]["hdr"], false);
        assert_eq!(v["jobs"][1]["overlays"].as_object().unwrap().len(), 1);
        assert_eq!(v["defaults"]["overlays"]["speed"]["style"], "bar");
    }

    #[test]
    fn keys_from_before_camera_paths_are_path_1() {
        let text = r#"{"version": 1, "jobs": [{"input": "/a.replay", "done": "/out/1-a-camera-3fa9c1.mkv",
            "camera": [{"t": 0, "preset": "first_person"}, {"t": 2, "preset": "orbit"}]}]}"#;
        let (back, problems) = read(text, &default_settings());
        assert!(problems.is_empty(), "{problems:?}");
        let j = &back.jobs[0];
        assert_eq!(j.done, None);
        assert_eq!((j.paths.len(), j.paths[0].no, j.paths[0].whole), (1, 1, true));
        assert_eq!(j.paths[0].done.as_deref(), Some(std::path::Path::new("/out/1-a-camera-3fa9c1.mkv")));
    }

    #[test]
    fn damaged_file_starts_fresh() {
        let d = default_settings();
        let text = serde_json::to_string(&write(&sample())).unwrap();
        let (back, problems) = read(&text[..text.len() / 2], &d);
        assert_eq!((back.jobs.len(), back.defaults == d), (0, true));
        assert!(problems[0].contains("not valid JSON"), "{problems:?}");
        let (back, problems) = read(r#"{"version": 2, "jobs": [{"input": "/a.dem"}]}"#, &d);
        assert!(back.jobs.is_empty() && problems[0].contains("newer app"), "{problems:?}");
    }

    #[test]
    fn partly_invalid_keeps_the_rest() {
        let d = default_settings();
        let mut v = write(&sample());
        v["defaults"]["exposure"] = json!(7);
        v["defaults"]["overlays"]["keys"]["size"] = json!(99);
        v["jobs"][1]["fps"] = json!(0);
        v["jobs"][1]["colour"] = json!(1);
        v["jobs"].as_array_mut().unwrap().insert(0, json!({"name": "no input"}));
        let (back, problems) = read(&v.to_string(), &d);
        assert_eq!(problems.len(), 5, "{problems:?}");
        assert_eq!(back.jobs.len(), 3);
        assert_eq!(back.defaults.exposure, d.exposure);
        assert_eq!((back.defaults.width, back.defaults.height), (2560, 1440));
        assert_eq!(back.defaults.speed.style, 1);
        assert_eq!(back.jobs[1].follow.as_ref().unwrap().name, "Player^");
        assert_eq!(back.jobs[1].mask, 1 | 1 << 1 | 1 << 12 | 1 << 14 | 1 << 17);
    }
}
