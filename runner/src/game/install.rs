// Finding things: a game's real install (read only), ffmpeg, a running game, files in any case; keeping the install clean.

use crate::error::{Kind, RenderError, Result};
use crate::game::profile::{Profile, ALL};
use crate::session::{Lab, Session};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// Game folders chosen in the app, by the game's variable name.
static CHOSEN: std::sync::Mutex<Vec<(&'static str, PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// A game's real install, read only: the game runs from it. The folder
/// chosen in the app, else its variable (CSS_DIR, TF2_DIR), else the Steam
/// library folders that have it.
pub fn find_install(game: &'static Profile) -> Result<PathBuf> {
    let chosen = CHOSEN.lock().unwrap().iter().find(|(env, _)| *env == game.install_env).map(|(_, d)| d.clone());
    if let Some(d) = chosen {
        return Ok(d);
    }
    if let Some(d) = std::env::var_os(game.install_env).filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    steam_libraries().iter().find_map(|l| install_in(game, l)).ok_or_else(|| {
        let message = old_version_in_steam(game).unwrap_or_else(|| {
            format!("can't find {} (its folder: {}; or set {})", game.name, game.install, game.install_env)
        });
        RenderError { game: Some(game), ..RenderError::new(Kind::Install, message) }
    })
}

/// Where the game's install may be, given `dir`: the install itself, the
/// game's folder inside it (cstrike), a Steam library or its `steamapps/common`.
fn around(game: &Profile, dir: &Path) -> Vec<PathBuf> {
    let common = Path::new("steamapps").join("common").join(game.install);
    [Some(dir.to_path_buf()), dir.parent().map(Path::to_path_buf), Some(dir.join(game.install)), Some(dir.join(common))]
        .into_iter()
        .flatten()
        .collect()
}

/// The game's install in or around `dir`.
pub fn install_in(game: &Profile, dir: &Path) -> Option<PathBuf> {
    around(game, dir).into_iter().find(|p| p.join(game.exe_path()).is_file())
}

/// A copy of the game in or around `dir` without the 64-bit program
/// everything here is built for: an older version, such as CS:S's 32-bit
/// beta branch. What to tell the user.
pub fn old_version(game: &Profile, dir: &Path) -> Option<String> {
    let p =
        around(game, dir).into_iter().find(|p| p.join(game.folder).is_dir() && !p.join(game.exe_path()).is_file())?;
    let exe = game.exe_path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Some(format!(
        "{} in {} is an older version without {exe}; Render Lab needs the current 64-bit game (in Steam: {}, Properties, Betas: None)",
        game.name,
        p.display(),
        game.install
    ))
}

/// `old_version` in the Steam libraries.
pub fn old_version_in_steam(game: &Profile) -> Option<String> {
    steam_libraries().iter().find_map(|l| old_version(game, l))
}

/// Uses `dir` as the game's install from now on (an install found by `install_in`).
pub fn choose_install(game: &'static Profile, dir: PathBuf) {
    let mut chosen = CHOSEN.lock().unwrap();
    chosen.retain(|(env, _)| *env != game.install_env);
    chosen.push((game.install_env, dir));
}

/// Steam's own records (read only): its folders, then the library folders
/// each one's libraryfolders.vdf lists.
fn steam_libraries() -> Vec<PathBuf> {
    let mut libs = steam_roots();
    for root in steam_roots() {
        if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
            for line in vdf.lines() {
                let parts: Vec<&str> = line.split('"').collect();
                if parts.len() >= 4 && parts[1] == "path" {
                    libs.push(PathBuf::from(parts[3].replace("\\\\", "\\")));
                }
            }
        }
    }
    libs
}

/// Where Steam itself lives: the registry's SteamPath on Windows; the native
/// and Flatpak folders on Linux.
fn steam_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        let steam = crate::child::command("reg")
            .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
            .output()
            .ok()
            .and_then(|o| {
                let text = String::from_utf8_lossy(&o.stdout).into_owned();
                text.lines().find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_string()))
            })
            .unwrap_or_else(|| r"C:\Program Files (x86)\Steam".to_string());
        // Steam writes it with forward slashes, which Explorer doesn't take: given one, it opens Documents.
        return vec![PathBuf::from(steam.replace('/', "\\"))];
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"]
        .iter()
        .map(|d| home.join(d))
        .filter(|d| d.is_dir())
        .collect()
}

/// Linux: <lab folder>/libs/libtier0_srv.so and libvstdlib_srv.so, the names
/// Metamod's loader asks for, as symlinks to the install's client libraries
/// (copies would give Metamod its own tier0: docs/game-folder.md). Made when
/// missing, so a newly installed game needs no hand setup.
#[cfg(unix)]
pub fn link_server_libs(libs: &Path, install: &Path) {
    let _ = std::fs::create_dir_all(libs);
    for name in ["tier0", "vstdlib"] {
        let link = libs.join(format!("lib{name}_srv.so"));
        if link.symlink_metadata().is_err() {
            let _ = std::os::unix::fs::symlink(install.join("bin/linux64").join(format!("lib{name}.so")), link);
        }
    }
}

/// The game's start script (cstrike.sh) picks the 64-bit game when `<-game folder>/bin/linux64/server.so` exists:
/// our folder's `bin` links the install's (made when missing, as `link_server_libs`).
#[cfg(unix)]
pub fn link_game_bin(ours: &Path, install_game: &Path) {
    let link = ours.join("bin");
    if link.symlink_metadata().is_err() {
        let _ = std::os::unix::fs::symlink(install_game.join("bin"), link);
    }
}

/// The games found installed on this machine, in the order of ALL.
pub fn installed() -> Vec<&'static Profile> {
    ALL.into_iter().filter(|g| find_install(g).is_ok()).collect()
}

/// ffmpeg/ffprobe: the copy a download bundles (`ffmpeg/bin`), else win-tools' on Windows, else PATH.
pub fn tool(lab: &Lab, name: &str) -> PathBuf {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let mut bundled = vec![lab.root.join("ffmpeg").join("bin").join(&exe)];
    if cfg!(windows) {
        bundled.push(lab.root.join("win-tools").join("ffmpeg").join("bin").join(&exe));
    }
    if let Some(p) = bundled.into_iter().find(|p| p.is_file()) {
        return p;
    }
    std::env::var_os("PATH")
        .and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(&exe)).find(|p| p.is_file()))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Every running copy of any game (one game at a time, whichever it is).
pub fn game_pids() -> Vec<u32> {
    ALL.iter().flat_map(|g| pids_of(g.exe())).collect()
}

fn pids_of(exe: &str) -> Vec<u32> {
    if cfg!(windows) {
        let out = crate::child::command("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {exe}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        out.lines().filter_map(|l| l.split("\",\"").nth(1).and_then(|p| p.trim_matches('"').parse().ok())).collect()
    } else {
        let out = Command::new("pgrep")
            .args(["-x", exe])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        out.split_whitespace().filter_map(|p| p.parse().ok()).collect()
    }
}

/// Whether the Steam client runs: the game needs it (without it the bot
/// never joins and the render fails half a minute later with no clue why).
/// Linux: the pid Steam writes to ~/.steam/steam.pid is alive. Windows: a
/// steam.exe runs (the game itself only shows "Steam must be running"); if
/// tasklist can't run at all, the render goes ahead rather than refusing.
pub fn steam_running() -> bool {
    if cfg!(windows) {
        let listed =
            crate::child::command("tasklist").args(["/FI", "IMAGENAME eq steam.exe", "/FO", "CSV", "/NH"]).output();
        return listed
            .map_or(true, |o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("\"steam.exe\""));
    }
    let Some(home) = std::env::var_os("HOME") else { return true };
    let pid = std::fs::read_to_string(Path::new(&home).join(".steam").join("steam.pid")).unwrap_or_default();
    let pid = pid.trim();
    !pid.is_empty() && Path::new("/proc").join(pid).exists()
}

/// A previous game may still be closing.
pub fn wait_for_no_game(s: &Session) -> Result<()> {
    for _ in 0..75 {
        if game_pids().is_empty() {
            return Ok(());
        }
        s.sleep(Session::POLL)?;
    }
    Ok(())
}

/// The engine writes srlmovie.WAV in some folders and srlmovie.wav in others.
pub fn find_any_case(folder: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .filter_map(|e| e.ok())
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

pub fn remove_any_case(folder: &Path, name: &str) {
    while let Some(p) = find_any_case(folder, name) {
        if std::fs::remove_file(&p).is_err() {
            break;
        }
    }
}

/// Puts cfg/config.base.cfg over cfg/config.cfg. The game saves every
/// archived setting into config.cfg when it quits, including ones a demo set
/// on the client while it played (sv_noclipspeed 14 from one demo changed how
/// replays draw, 2026-11-12). Resetting before every launch and after every
/// quit means no render depends on what the one before it played.
pub fn reset_config(game_dir: &Path) {
    let base = game_dir.join("cfg").join("config.base.cfg");
    if base.exists() {
        let _ = std::fs::copy(base, game_dir.join("cfg").join("config.cfg"));
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&p, out),
            Ok(_) => out.push(p),
            Err(_) => {}
        }
    }
}

pub fn snapshot(install: &Path) -> HashSet<PathBuf> {
    let mut files = vec![];
    walk(install, &mut files);
    files.into_iter().collect()
}

/// Deletes the files the game created in the real install: only files that
/// weren't there at launch and were made after it.
pub fn clean_install(s: &mut Session, install: &Path, before: &HashSet<PathBuf>, launched: SystemTime) {
    let mut files = vec![];
    walk(install, &mut files);
    let since = launched - Duration::from_secs(2);
    let mut removed: Vec<String> = files
        .into_iter()
        .filter(|p| !before.contains(p))
        .filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t >= since))
        .filter(|p| std::fs::remove_file(p).is_ok())
        .map(|p| p.strip_prefix(install).unwrap_or(&p).to_string_lossy().into_owned())
        .collect();
    removed.sort();
    if !removed.is_empty() {
        s.say(format!("removed what the game wrote in the real install: {}", removed.join(", ")));
    }
}

/// The map in our game folder's maps (css/cstrike/maps); copied there from
/// the real install's custom/<folder>/maps, maps or download/maps (read only)
/// if it's only there.
/// A map in the game's install, where the game would load it from: the file
/// and its folder under the game's.
fn install_map(install: &Path, game: &Profile, map: &str) -> Option<(PathBuf, PathBuf)> {
    let content = install.join(game.folder);
    // The real game's order: custom/<folder> (alphabetical), the game folder, download.
    let mut custom: Vec<PathBuf> = std::fs::read_dir(content.join("custom"))
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).map(|e| Path::new("custom").join(e.file_name())).collect())
        .unwrap_or_default();
    custom.sort();
    let subs =
        custom.into_iter().map(|c| c.join("maps")).chain([PathBuf::from("maps"), Path::new("download").join("maps")]);
    subs.map(|sub| (content.join(&sub).join(format!("{map}.bsp")), sub)).find(|(src, _)| src.exists())
}

/// The file the game loads `map` from, ours or the install's (read only).
pub fn map_file(lab: &crate::session::Lab, game: &'static Profile, map: &str) -> Option<PathBuf> {
    let ours = lab.game_dir(game).join("maps").join(format!("{map}.bsp"));
    if ours.exists() {
        return Some(ours);
    }
    install_map(&find_install(game).ok()?, game, map).map(|(src, _)| src)
}

/// Momentum: the install's map linked into our game folder (a copy on another drive), again whenever the install's
/// changes; a map only our folder has (downloaded by the app) stays. Left only in the install, the engine read part
/// of the map from another game's copy that gameinfo's mount adds (a player's CS:S bhop_monority), and the props
/// failed to load: docs/decisions/momentum-map-in-game-folder.md.
pub fn link_map(s: &Session, game: &'static Profile, map: &str) -> Result<PathBuf> {
    let dst = s.lab.game_dir(game).join("maps").join(format!("{map}.bsp"));
    if let Some((src, _)) = install_map(&find_install(game)?, game, map) {
        let linked = std::fs::create_dir_all(dst.parent().unwrap_or(Path::new(".")))
            .and_then(|_| crate::game::mirror::link_file(&src, &dst));
        linked.map_err(|e| RenderError::io(Kind::Game, "linking the map into the game folder", e))?;
        return Ok(dst);
    }
    if dst.exists() {
        return Ok(dst);
    }
    Err(RenderError::missing_map(
        game,
        map,
        format!("missing map {map}: put {map}.bsp in {}", dst.parent().unwrap_or(Path::new(".")).display()),
    ))
}

pub fn find_map(s: &mut Session, game: &'static Profile, map: &str, copy: bool) -> Result<PathBuf> {
    let dst = s.lab.game_dir(game).join("maps").join(format!("{map}.bsp"));
    if dst.exists() {
        return Ok(dst);
    }
    let install = find_install(game)?;
    if let Some((src, sub)) = install_map(&install, game, map) {
        if copy {
            s.say(format!("copying {map}.bsp from the {} install ({})", game.name, sub.display()));
            let _ = std::fs::create_dir_all(dst.parent().unwrap());
            std::fs::copy(&src, &dst).map_err(|e| RenderError::io(Kind::Game, "copying the map", e))?;
        }
        return Ok(dst);
    }
    Err(RenderError::missing_map(
        game,
        map,
        format!("missing map {map}: put {map}.bsp in {}", dst.parent().unwrap().display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::profile::CSS;

    /// A Steam library with CS:S: found from the library, the install or its
    /// cstrike folder; without its 64-bit program it's an older version.
    #[test]
    fn finds_the_install_around_a_chosen_folder() {
        let lib = std::env::temp_dir().join(format!("srl-install-test-{}", std::process::id()));
        let install = lib.join("steamapps").join("common").join(CSS.install);
        std::fs::create_dir_all(install.join(CSS.folder)).unwrap();
        assert_eq!(install_in(&CSS, &lib), None);
        assert!(old_version(&CSS, &install.join(CSS.folder)).unwrap().contains("Betas: None"));
        std::fs::write(install.join(CSS.exe_path()), b"").unwrap();
        for dir in [lib.clone(), install.clone(), install.join(CSS.folder)] {
            assert_eq!(install_in(&CSS, &dir).as_deref(), Some(install.as_path()), "{dir:?}");
            assert_eq!(old_version(&CSS, &dir), None, "{dir:?}");
        }
        std::fs::remove_dir_all(&lib).unwrap();
    }
}
