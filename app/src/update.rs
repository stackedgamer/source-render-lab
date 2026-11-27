// The update notice: once at start, asks GitHub for the latest release and shows it in the header when it's newer.

use crate::{AppWindow, StateOf};
use serde_json::{json, Value};
use slint::ComponentHandle;
use std::path::PathBuf;

/// The repository releases come from ("owner/name"), set when release builds
/// are made (`SRL_GITHUB_REPO`); a build without it never checks.
const REPO: Option<&str> = option_env!("SRL_GITHUB_REPO");
/// Sent instead of anything about the user or the machine.
const USER_AGENT: &str = "source-render-lab";
const FILE: &str = "updates.json";

/// Starts the check in the background, unless it's turned off
/// (`"check": false` in updates.json, or SRL_NO_UPDATE_CHECK) or a test runs.
pub(crate) fn wire(ui: &AppWindow) {
    ui.state().on_open_update(|url| open(&url));
    ui.state().on_hide_update({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let version = ui.state().get_update_version().to_string();
            write_prefs(&json!({ "check": prefs().get("check").cloned().unwrap_or(true.into()), "skipped": version }));
            ui.state().set_update_version("".into());
        }
    });
    let Some(repo) = REPO else { return };
    if std::env::var_os("SRL_APP_TEST").is_some() || std::env::var_os("SRL_NO_UPDATE_CHECK").is_some() {
        return;
    }
    let prefs = prefs();
    if prefs.get("check").and_then(Value::as_bool) == Some(false) {
        return;
    }
    let skipped = prefs.get("skipped").and_then(Value::as_str).unwrap_or("").to_string();
    let ui = ui.as_weak();
    std::thread::spawn(move || {
        let Some((tag, url)) = latest(repo) else { return };
        if tag == skipped || !newer(&tag, env!("CARGO_PKG_VERSION")) {
            return;
        }
        let _ = ui.upgrade_in_event_loop(move |ui| {
            ui.state().set_update_version(tag.into());
            ui.state().set_update_url(url.into());
        });
    });
}

/// The latest release's tag and page; None on any failure (offline, no releases).
fn latest(repo: &str) -> Option<(String, String)> {
    let agent = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .new_agent();
    let text = agent
        .get(&format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    let body: Value = serde_json::from_str(&text).ok()?;
    let tag = body.get("tag_name")?.as_str()?.to_string();
    let url = body.get("html_url")?.as_str()?.to_string();
    url.starts_with("https://github.com/").then_some((tag, url))
}

/// Whether tag ("v1.2.3" or "1.2.3") is a higher version than current.
fn newer(tag: &str, current: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> {
        v.trim_start_matches('v').split('-').next()?.split('.').map(|n| n.parse().ok()).collect()
    };
    match (parse(tag), parse(current)) {
        (Some(t), Some(c)) => t > c,
        _ => false,
    }
}

fn open(url: &str) {
    if !url.starts_with("https://github.com/") {
        return;
    }
    let _ = if cfg!(windows) {
        srl_runner::child::command("explorer").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
}

fn path() -> Option<PathBuf> {
    crate::saved::dir().map(|d| d.join(FILE))
}

fn prefs() -> Value {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({}))
}

fn write_prefs(v: &Value) {
    if let Some(p) = path() {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
        let _ = std::fs::write(p, serde_json::to_string_pretty(v).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn compares_versions() {
        assert!(newer("v0.2.0", "0.1.0"));
        assert!(newer("0.1.10", "0.1.9"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("v0.0.9", "0.1.0"));
        assert!(!newer("nightly", "0.1.0"));
    }
}
