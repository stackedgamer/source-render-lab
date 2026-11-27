// Custom player models: the ones the game can load (our game folder, the install's custom/*), and copying one in with its textures.

use crate::game::profile::Profile;
use std::path::{Path, PathBuf};

/// Every player model the game would find as a loose file, as the game names
/// them ("models/player/…/x.mdl"): in our game folder, then the install's
/// custom/* folders. Only models with vertices (a .vvd beside them), so the
/// animation-only ones that others include are left out; only names the
/// runner's `player_model` takes.
pub fn list(game_dir: &Path, install: Option<&Path>, game: &Profile) -> Vec<String> {
    let mut roots = vec![game_dir.to_path_buf()];
    if let Some(install) = install {
        let mut custom: Vec<PathBuf> = std::fs::read_dir(install.join(game.folder).join("custom"))
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
            .unwrap_or_default();
        custom.sort();
        roots.extend(custom);
    }
    let mut out = vec![];
    for root in roots {
        let mut found = vec![];
        walk(&root.join("models").join("player"), &mut found);
        for mdl in found {
            let Ok(rel) = mdl.strip_prefix(&root) else { continue };
            let name = rel.to_string_lossy().replace('\\', "/");
            if mdl.with_extension("vvd").is_file() && crate::camera::player_model(&name).is_ok() && !out.contains(&name)
            {
                out.push(name);
            }
        }
    }
    out.sort_by_key(|n| n.to_ascii_lowercase());
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mdl")) {
            out.push(p);
        }
    }
}

/// A model's short name for lists: "chicken/t/chicken-t" for
/// "models/player/chicken/t/chicken-t.mdl".
pub fn label(name: &str) -> &str {
    let n = name.strip_prefix("models/player/").unwrap_or(name);
    n.strip_suffix(".mdl").unwrap_or(n)
}

/// Copies a model (any .mdl under a folder that has models/player/ in its
/// path) into our game folder: its files (.mdl, .vvd, .phy, the .vtx), the
/// models it includes when they sit beside it, and its textures (each .vmt
/// its header names, and the .vtf files those name). Gives the name the game
/// knows it by.
pub fn import(game_dir: &Path, mdl: &Path) -> Result<String, String> {
    let (root, rel) = split_at_models(mdl).ok_or("pick a .mdl file inside a models/player folder")?;
    let name = rel.to_string_lossy().replace('\\', "/");
    crate::camera::player_model(&name).map_err(|_| {
        format!("{name}: the path may only have letters, digits, - _ . and /, so the game can be told to use it")
    })?;
    copy_model(&root, &rel, game_dir, 0)?;
    Ok(name)
}

/// The folder above models/ and the path from there ("models/player/…").
fn split_at_models(mdl: &Path) -> Option<(PathBuf, PathBuf)> {
    let parts: Vec<_> = mdl.components().collect();
    let i = parts.windows(2).rposition(|w| {
        w[0].as_os_str().eq_ignore_ascii_case("models") && w[1].as_os_str().eq_ignore_ascii_case("player")
    })?;
    let root: PathBuf = parts[..i].iter().collect();
    let rel: PathBuf = parts[i..].iter().collect();
    Some((root, rel))
}

fn copy_model(root: &Path, rel: &Path, game_dir: &Path, depth: u32) -> Result<(), String> {
    let src = root.join(rel);
    let data = std::fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
    let header = Header::read(&data).ok_or_else(|| format!("{} isn't a model file", src.display()))?;
    // The model's own files: same name, any of the model extensions.
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let dir = src.parent().unwrap_or(root);
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let file = e.file_name().to_string_lossy().to_ascii_lowercase();
        let model_file = [".mdl", ".vvd", ".phy", ".vtx", ".ani"].iter().any(|x| file.ends_with(x));
        if model_file && file.split('.').next() == Some(stem.as_str()) {
            let to = game_dir.join(rel.parent().unwrap_or(Path::new(""))).join(e.file_name());
            copy(&e.path(), &to)?;
        }
    }
    // Its textures: each folder × name the header gives, as a .vmt, then the .vtf files it names.
    for cd in &header.texture_dirs {
        for tex in &header.textures {
            let vmt = Path::new("materials").join(format!("{cd}{tex}.vmt").replace('\\', "/"));
            let Some(found) = find_ci(root, &vmt) else { continue };
            copy(&found, &game_dir.join(&vmt))?;
            let text = std::fs::read_to_string(&found).unwrap_or_default();
            for value in text.split('"').skip(1).step_by(2) {
                let vtf = Path::new("materials").join(format!("{}.vtf", value.trim().replace('\\', "/")));
                if let Some(f) = find_ci(root, &vtf) {
                    copy(&f, &game_dir.join(&vtf))?;
                }
            }
        }
    }
    // Models it includes (its animations, often), when they're under the same folder.
    if depth < 4 {
        for inc in &header.includes {
            let inc = inc.replace('\\', "/");
            let inc_rel = if inc.to_ascii_lowercase().starts_with("models/") {
                PathBuf::from(inc)
            } else {
                Path::new("models").join(inc)
            };
            // Not there: the game has it (a stock one) or it never did; the model still loads.
            if let Some(found) = find_ci(root, &inc_rel) {
                let rel = found.strip_prefix(root).unwrap_or(&inc_rel).to_path_buf();
                copy_model(root, &rel, game_dir, depth + 1)?;
            }
        }
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", from.display()))
}

/// `rel` under `root`, matching each part in any case (the game ignores case; Linux doesn't).
fn find_ci(root: &Path, rel: &Path) -> Option<PathBuf> {
    let mut at = root.to_path_buf();
    for part in rel.components() {
        let want = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        let exact = at.join(part);
        at = if exact.exists() {
            exact
        } else {
            std::fs::read_dir(&at)
                .ok()?
                .flatten()
                .find(|e| e.file_name().to_string_lossy().to_ascii_lowercase() == want)?
                .path()
        };
    }
    at.is_file().then_some(at)
}

/// What a model file's header (studiohdr_t, versions 44-49) says about its textures and included models.
struct Header {
    textures: Vec<String>,
    texture_dirs: Vec<String>,
    includes: Vec<String>,
}

impl Header {
    fn read(d: &[u8]) -> Option<Header> {
        let int = |o: usize| d.get(o..o + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let text = |o: usize| {
            let s = d.get(o..)?;
            let end = s.iter().position(|b| *b == 0)?;
            Some(String::from_utf8_lossy(&s[..end]).into_owned())
        };
        if d.get(0..4)? != b"IDST" || !(44..=49).contains(&int(4)?) {
            return None;
        }
        let list = |count: usize, at: usize, stride: usize, name: &dyn Fn(usize) -> Option<usize>| {
            (0..count.min(256)).filter_map(|k| text(name(at + k * stride)?)).collect::<Vec<_>>()
        };
        // mstudiotexture_t (64 bytes): its name's offset from itself first.
        let textures = list(int(204)?, int(208)?, 64, &|o| Some(o + int(o)?));
        // The texture folders: offsets from the header's start.
        let texture_dirs = list(int(212)?, int(216)?, 4, &|o| int(o));
        // mstudiomodelgroup_t (8 bytes): label, then the file's name, each from itself.
        let includes = list(int(336)?, int(340)?, 8, &|o| Some(o + int(o + 4)?));
        Some(Header { textures, texture_dirs, includes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_splits_at_models_player() {
        let (root, rel) = split_at_models(Path::new("/x/custom/pack/models/player/chicken/t/c.mdl")).unwrap();
        assert_eq!(root, Path::new("/x/custom/pack"));
        assert_eq!(rel, Path::new("models/player/chicken/t/c.mdl"));
        assert!(split_at_models(Path::new("/x/models/weapons/c.mdl")).is_none());
        assert_eq!(label("models/player/chicken/t/c.mdl"), "chicken/t/c");
    }

    #[test]
    fn a_header_gives_textures_and_includes() {
        let mut d = vec![0u8; 600];
        d[0..4].copy_from_slice(b"IDST");
        d[4..8].copy_from_slice(&44i32.to_le_bytes());
        let put = |d: &mut Vec<u8>, o: usize, v: i32| d[o..o + 4].copy_from_slice(&v.to_le_bytes());
        // one texture at 400 named at 470; one folder string at 480, its offset at 420; one include at 430 named at 500.
        put(&mut d, 204, 1);
        put(&mut d, 208, 400);
        put(&mut d, 400, 70);
        d[470..475].copy_from_slice(b"skin\0");
        put(&mut d, 212, 1);
        put(&mut d, 216, 420);
        put(&mut d, 420, 480);
        d[480..496].copy_from_slice(b"models\\player\\a\0");
        put(&mut d, 336, 1);
        put(&mut d, 340, 430);
        put(&mut d, 434, 70);
        d[500..514].copy_from_slice(b"player/an.mdl\0");
        let h = Header::read(&d).unwrap();
        assert_eq!(
            (h.textures, h.texture_dirs, h.includes),
            (vec!["skin".into()], vec!["models\\player\\a".into()], vec!["player/an.mdl".into()])
        );
    }
}
