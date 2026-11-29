// Adding a SourceJump run by its ID or link: the run box (a Momentum map goes to momentum/). Local only.
//
// The same as runner/fetch_replays.py: run info from GET /v1/runs/<id>, the
// replay from GET /v1/replays/<id>, saved as data/beta/run<id>.replay with
// run<id>.json beside it. Only public pages are read; nothing about the user
// is sent. Its map then goes through the missing-maps check like any file.

use crate::queue::add_paths;
use crate::toast::toast;
use crate::{lab_dir, AppWindow, StateOf};
use slint::ComponentHandle;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) const SITE: &str = "https://beta.sourcejump.net";
const MAX_REPLAY: u64 = 256 << 20;

/// "3573", "https://beta.sourcejump.net/runs/3573" (or sourcejump.net, any
/// trailing path or query) to 3573.
pub fn parse_run_id(s: &str) -> Option<u64> {
    let s = s.trim();
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse().ok();
    }
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).unwrap_or(s);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if !(host == "sourcejump.net" || host.ends_with(".sourcejump.net")) {
        return None;
    }
    let after = path.strip_prefix("runs/")?;
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub struct Fetched {
    pub replay: PathBuf,
    pub info: serde_json::Value,
}

fn status_msg(e: ureq::Error, id: u64, what: &str) -> String {
    match e {
        ureq::Error::StatusCode(404) => {
            if what == "run" {
                format!("SourceJump has no run {id}")
            } else {
                format!("SourceJump has no replay for run {id}")
            }
        }
        e => format!("couldn't reach SourceJump ({e})"),
    }
}

/// Fetches run `id` into data/beta/ (the replay is skipped if already there).
pub fn fetch(lab: &Path, id: u64) -> Result<Fetched, String> {
    let agent = crate::maps::agent();
    let info: serde_json::Value = agent
        .get(format!("{SITE}/v1/runs/{id}"))
        .call()
        .map_err(|e| status_msg(e, id, "run"))?
        .body_mut()
        .with_config()
        .limit(8 << 20)
        .read_to_string()
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or("SourceJump's answer looks wrong")?;
    if info["replay"].is_null() {
        return Err(format!("run {id} has no replay on SourceJump"));
    }
    let dir = lab.join("data").join("beta");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("run{id}.replay"));
    if !path.exists() {
        let resp = agent.get(format!("{SITE}/v1/replays/{id}")).call().map_err(|e| status_msg(e, id, "replay"))?;
        let mut data = vec![];
        resp.into_body().into_reader().take(MAX_REPLAY + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
        if data.len() as u64 > MAX_REPLAY {
            return Err("the replay is too big".into());
        }
        let part = dir.join(format!("run{id}.replay.part"));
        std::fs::write(&part, &data).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
    }
    // Run info beside the replay, without the route (the replay has it all).
    let mut keep = info.clone();
    if let Some(r) = keep["replay"].as_object_mut() {
        r.remove("route");
    }
    let _ = std::fs::write(dir.join(format!("run{id}.json")), serde_json::to_vec_pretty(&keep).unwrap_or_default());
    Ok(Fetched { replay: path, info })
}

/// A run's info file beside a replay (run<id>.json, written here or by
/// fetch_replays.py): (title, a line about the run).
pub fn describe(replay: &Path) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(replay.with_extension("json")).ok()?).ok()?;
    let id = run_id(&v)?;
    let player = v["player"]["name"].as_str().unwrap_or("?");
    let style = v["style"].as_str().unwrap_or("");
    let t = v["time"].as_f64().unwrap_or(0.0);
    let time = if t >= 60.0 { format!("{}:{:06.3}", (t / 60.0) as u64, t % 60.0) } else { format!("{t:.3} s") };
    Some((format!("Run {id} · {player}"), format!("SourceJump run · {style} · {time}")))
}

/// A SourceJump run's ID in its info file.
fn run_id(v: &serde_json::Value) -> Option<u64> {
    v["id"].as_u64().or(v["run_id"].as_u64())
}

/// The SourceJump run a replay is, by its info file.
pub(crate) fn run_of(replay: &Path) -> Option<u64> {
    run_id(&serde_json::from_slice(&std::fs::read(replay.with_extension("json")).ok()?).ok()?)
}

/// The run box: a run by ID or link, fetched into data/beta/, then queued.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_add_run({
        move |text| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.state().get_run_busy() {
                return;
            }
            let Some(id) = parse_run_id(&text) else {
                if let Some(map) = crate::momentum::api::parse_map(&text) {
                    crate::momentum::look_up(&ui, map);
                    return;
                }
                ui.state().set_run_error(true);
                ui.state().set_run_status("Paste a SourceJump run ID or link, or a Momentum map's name or link".into());
                return;
            };
            ui.state().set_run_busy(true);
            ui.state().set_run_error(false);
            ui.state().set_run_status(format!("Getting run {id}…").into());
            let weak = weak.clone();
            std::thread::spawn(move || {
                let res = fetch(&lab_dir(), id);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    ui.state().set_run_busy(false);
                    match res {
                        Ok(f) => {
                            ui.state().set_run_status("".into());
                            ui.state().set_run_input("".into());
                            let map = f.info["map"].as_str().unwrap_or("?").to_string();
                            add_paths(weak.clone(), vec![f.replay]);
                            toast(&ui, &format!("Added run {id} on {map}"));
                        }
                        Err(e) => {
                            ui.state().set_run_error(true);
                            ui.state().set_run_status(e.into());
                        }
                    }
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::parse_run_id;
    #[test]
    fn ids_and_links() {
        assert_eq!(parse_run_id(" 3573 "), Some(3573));
        assert_eq!(parse_run_id("https://beta.sourcejump.net/runs/3573"), Some(3573));
        assert_eq!(parse_run_id("beta.sourcejump.net/runs/3573?x=1"), Some(3573));
        assert_eq!(parse_run_id("https://sourcejump.net/runs/12/"), Some(12));
        assert_eq!(parse_run_id("https://evil.example/runs/3573"), None);
        assert_eq!(parse_run_id("https://beta.sourcejump.net/maps/bhop_x"), None);
        assert_eq!(parse_run_id("abc"), None);
    }
}
