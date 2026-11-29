// What each map's races line runs made from a demo up on (docs/race.md): SourceJump's start zone, fetched once a
// map, or one you set (a start line on the Camera page, a zones file), which wins. Kept in race_starts.json in the
// app's config folder; only the map's name goes to SourceJump.

use crate::queue::APP;
use crate::AppWindow;
use serde_json::{json, Value};
use slint::Weak;
use srl_runner::replay::race_start::RaceStart;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const FILE: &str = "race_starts.json";

/// Where a map's start came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum From {
    SourceJump,
    /// A start line set on the Camera page.
    Line,
    /// A zones file loaded by hand (shavit-zones-json, as SourceJump serves them).
    File,
}

impl From {
    const NAMES: [&'static str; 3] = ["sourcejump", "line", "file"];
    fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
    fn parse(s: &str) -> Option<From> {
        [From::SourceJump, From::Line, From::File].into_iter().find(|f| f.name() == s)
    }
}

#[derive(Default)]
struct Starts {
    loaded: bool,
    /// By the map's name in lower case.
    maps: BTreeMap<String, (RaceStart, From)>,
    /// Maps asked of SourceJump this run (none there, or on its way).
    asked: HashSet<String>,
}

thread_local! {
    static STARTS: RefCell<Starts> = RefCell::new(Starts::default());
}

fn with<T>(f: impl FnOnce(&mut Starts) -> T) -> T {
    STARTS.with(|s| {
        let mut s = s.borrow_mut();
        if !s.loaded {
            s.loaded = true;
            s.maps = crate::saved::dir()
                .and_then(|d| std::fs::read(d.join(FILE)).ok())
                .map(|b| read(&b))
                .unwrap_or_default();
        }
        f(&mut s)
    })
}

fn read(bytes: &[u8]) -> BTreeMap<String, (RaceStart, From)> {
    let v: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let mut out = BTreeMap::new();
    for (map, e) in v["maps"].as_object().into_iter().flatten() {
        let (Some(from), Ok(start)) = (e["from"].as_str().and_then(From::parse), RaceStart::from_json(&e["start"]))
        else {
            continue;
        };
        if start != RaceStart::Auto {
            out.insert(map.to_lowercase(), (start, from));
        }
    }
    out
}

fn save(s: &Starts) {
    let Some(dir) = crate::saved::dir() else { return };
    let maps: serde_json::Map<String, Value> = s
        .maps
        .iter()
        .map(|(m, (start, from))| (m.clone(), json!({ "from": from.name(), "start": start.to_json() })))
        .collect();
    let text = serde_json::to_string_pretty(&json!({ "version": 1, "maps": maps })).unwrap_or_default();
    let tmp = dir.join(format!("{FILE}.tmp"));
    if std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(&tmp, text))
        .and_then(|_| std::fs::rename(&tmp, dir.join(FILE)))
        .is_err()
    {
        eprintln!("couldn't save {FILE} in {}", dir.display());
    }
}

/// The start a map's races use, and where it came from (None: by place against a shavit run).
pub(crate) fn get(map: &str) -> Option<(RaceStart, From)> {
    with(|s| s.maps.get(&map.to_lowercase()).cloned())
}

/// The job's `race_start` for a map.
pub(crate) fn job_value(map: &str) -> Value {
    get(map).map_or(Value::Null, |(s, _)| s.to_json())
}

/// A start of your own for a map; the races of that map are checked again.
pub(crate) fn set(weak: &Weak<AppWindow>, map: &str, start: RaceStart, from: From) {
    with(|s| {
        s.maps.insert(map.to_lowercase(), (start, from));
        save(s);
    });
    recheck(weak, map);
}

/// Yours forgotten: SourceJump's zone again (asked anew), else by place.
pub(crate) fn reset(weak: &Weak<AppWindow>, map: &str) {
    let key = map.to_lowercase();
    with(|s| {
        s.maps.remove(&key);
        s.asked.remove(&key);
        save(s);
    });
    recheck(weak, map);
    fetch(weak, map);
}

/// SourceJump's start zone for a map, asked once a run when a race of it has none (on a thread).
pub(crate) fn fetch(weak: &Weak<AppWindow>, map: &str) {
    let key = map.to_lowercase();
    let ask = with(|s| !s.maps.contains_key(&key) && s.asked.insert(key.clone()));
    if !ask || map.is_empty() || !map.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) {
        return;
    }
    let (weak, map) = (weak.clone(), map.to_string());
    std::thread::spawn(move || {
        let url = format!("{}/v1/maps/{map}/zones", crate::sourcejump::SITE);
        let body = crate::maps::agent()
            .get(&url)
            .call()
            .ok()
            .and_then(|mut r| r.body_mut().with_config().limit(1 << 20).read_to_string().ok());
        let Some(start) = body.as_deref().and_then(start_zone) else { return };
        let _ = slint::invoke_from_event_loop(move || {
            let added = with(|s| {
                let fresh = !s.maps.contains_key(&key);
                if fresh {
                    s.maps.insert(key.clone(), (start, From::SourceJump));
                    save(s);
                }
                fresh
            });
            if added {
                recheck(&weak, &map);
            }
        });
    });
}

/// The main course's start zone in shavit-zones-json (a list of {"type", "track", "point_a", "point_b"}).
pub(crate) fn start_zone(text: &str) -> Option<RaceStart> {
    let v: Value = serde_json::from_str(text).ok()?;
    let z = v.as_array()?.iter().find(|z| z["type"] == "start" && z["track"].as_u64().unwrap_or(0) == 0)?;
    RaceStart::from_json(&json!({ "zone": [z["point_a"], z["point_b"]] })).ok()
}

/// A zones file picked by hand, for a map.
pub(crate) fn load_file(weak: &Weak<AppWindow>, map: &str, path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("couldn't read it ({e})"))?;
    let start = start_zone(&text).ok_or("no start zone in it (a shavit zones file, as SourceJump serves them)")?;
    set(weak, map, start, From::File);
    Ok(())
}

/// The race rows of a map, checked again (the check lines them up).
fn recheck(weak: &Weak<AppWindow>, map: &str) {
    let ids: Vec<u64> = APP.with(|a| {
        a.borrow()
            .items
            .iter()
            .filter(|it| it.is_race() && it.map.eq_ignore_ascii_case(map) && it.state != crate::queue::State::Rendering)
            .map(|it| it.id)
            .collect()
    });
    if !ids.is_empty() {
        crate::runner::check_items(weak.clone(), ids);
    }
}

/// A line about a map's start for the RACE settings: what lines its runs up.
pub(crate) fn describe(map: &str) -> String {
    match get(map) {
        Some((_, From::SourceJump)) => "SourceJump's start zone".into(),
        Some((_, From::File)) => "The start zone from your file".into(),
        Some((_, From::Line)) => "Your start line".into(),
        None => "No start zone: by place against a shavit run".into(),
    }
}

/// The selected race's map.
fn selected_map() -> Option<String> {
    APP.with(|a| {
        let a = a.borrow();
        a.sel.and_then(|i| a.items.get(i)).filter(|it| it.is_race()).map(|it| it.map.clone())
    })
}

pub(crate) fn wire(ui: &AppWindow) {
    use crate::StateOf;
    use slint::ComponentHandle;
    let weak = ui.as_weak();
    ui.state().on_race_start_file({
        let weak = weak.clone();
        move || {
            let Some(map) = selected_map() else { return };
            let weak = weak.clone();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .set_title(format!("A zones file for {map}"))
                    .add_filter("Zones", &["json"])
                    .pick_file();
                let _ = slint::invoke_from_event_loop(move || {
                    let (Some(path), Some(ui)) = (picked, weak.upgrade()) else { return };
                    match load_file(&weak, &map, &path) {
                        Ok(()) => crate::queue::refresh(&ui),
                        Err(e) => crate::toast::toast_for(&ui, &format!("That zones file: {e}"), 6000),
                    }
                });
            });
        }
    });
    ui.state().on_race_start_reset(move || {
        let (Some(map), Some(ui)) = (selected_map(), weak.upgrade()) else { return };
        reset(&weak, &map);
        crate::queue::refresh(&ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_start_zone_of_a_zones_file() {
        let text = r#"[{"type":"end","track":0,"point_a":[1,2,3],"point_b":[4,5,6]},
            {"type":"start","track":1,"point_a":[0,0,0],"point_b":[9,9,9]},
            {"type":"start","track":0,"id":2,"point_a":[-8192.0,4480.0,65.031],"point_b":[-7936.0,4656.0,192.031]}]"#;
        assert_eq!(start_zone(text), Some(RaceStart::Zone([-8192.0, 4480.0, 65.031], [-7936.0, 4656.0, 192.031])));
        assert_eq!(start_zone("[]"), None);
        assert_eq!(start_zone("not json"), None);
    }

    #[test]
    fn saved_starts_read_back() {
        let line = RaceStart::Line { at: [1.0, 2.0, 3.0], yaw: 45.0 };
        let text = json!({"version": 1, "maps": {
            "BHOP_Fury": {"from": "line", "start": line.to_json()},
            "bad": {"from": "nowhere", "start": null},
        }});
        let m = read(text.to_string().as_bytes());
        assert_eq!(m.len(), 1);
        assert_eq!(m["bhop_fury"], (line, From::Line));
    }
}
