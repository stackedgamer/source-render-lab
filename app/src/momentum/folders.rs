// Momentum replays on disk: the installed game's own folders (momtv/local, momtv/online, opened read only) and the info file beside a downloaded run.

use super::api::{Board, Run};
use super::{board_name, fmt_time};
use srl_runner::game::install::find_install;
use srl_runner::game::profile::MOMENTUM;
use std::path::{Path, PathBuf};

/// The installed game's momtv folder, found the way the runner finds the install.
pub(super) fn momtv() -> Option<PathBuf> {
    Some(find_install(&MOMENTUM).ok()?.join(MOMENTUM.folder).join("momtv")).filter(|d| d.is_dir())
}

/// Opens momtv/local (your own runs) or momtv/online (runs watched in the
/// game, one folder per map ID) in the desktop's file manager.
pub(super) fn open(online: bool) -> Result<(), String> {
    let dir = momtv().ok_or("Momentum isn't installed, or hasn't saved any replays yet")?;
    let dir = dir.join(if online { "online" } else { "local" });
    if !dir.is_dir() {
        return Err(format!("Momentum hasn't made {} yet", dir.display()));
    }
    let opener = if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener)
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("couldn't open the folder: {e}"))
}

/// The run's info beside its replay (<file>.json), for the queue row.
pub(super) fn write_info(replay: &Path, map: &str, b: Board, r: &Run) {
    let v = serde_json::json!({
        "source": "momentum",
        "map": map,
        "player": r.player,
        "rank": r.rank,
        "time": r.time,
        "gamemode": b.gamemode,
        "style": b.style,
        "replayHash": r.hash,
    });
    let _ = std::fs::write(replay.with_extension("json"), serde_json::to_vec_pretty(&v).unwrap_or_default());
}

/// A downloaded run's (title, a line about the run), from its info file.
pub(crate) fn describe(replay: &Path) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(replay.with_extension("json")).ok()?).ok()?;
    if v["source"] != "momentum" {
        return None;
    }
    let b = Board { gamemode: v["gamemode"].as_u64()?, style: v["style"].as_u64()? };
    let title = format!("{} · {}", v["map"].as_str()?, v["player"].as_str()?);
    let line = format!("Momentum #{} · {} · {}", v["rank"].as_u64()?, board_name(b), fmt_time(v["time"].as_f64()?));
    Some((title, line))
}
