// Windows: a mirror of a Strata game's install that the game runs from, with DXVK's libraries beside its program.

use crate::error::{Kind, RenderError, Result};
use crate::game::profile::Profile;
use crate::session::Session;
use std::path::{Path, PathBuf};

/// DXVK's two libraries: Windows looks beside the program first, so the game
/// loads these instead of the system's D3D11 and draws through Vulkan.
const DXVK: [&str; 2] = ["dxgi.dll", "d3d11.dll"];

/// The install mirrored in our game's folder (`momentum/install`): the
/// program's folder (`bin/win64`) as links to the install's files (copies on
/// another drive) plus DXVK's libraries, every other folder a junction into
/// the install. Nothing in the install changes. Kept between renders; a file
/// the install has changed is linked again. Returns the mirror's root.
pub fn with_dxvk(s: &Session, game: &Profile, install: &Path) -> Result<PathBuf> {
    let dxvk = s.lab.root.join("dxvk");
    for f in DXVK {
        if !dxvk.join(f).is_file() {
            return Err(RenderError::new(
                Kind::Game,
                format!("{} needs DXVK's {f} in {} (docs/windows.md)", game.name, dxvk.display()),
            ));
        }
    }
    let root = s.lab.root.join(game.lab_folder).join("install");
    let bin = game.exe_path().parent().map(Path::to_path_buf).unwrap_or_default();
    mirror_dir(install, &root, &bin)
        .map_err(|e| RenderError::new(Kind::Game, format!("mirroring {} into {}: {e}", game.name, root.display())))?;
    for f in DXVK {
        std::fs::copy(dxvk.join(f), root.join(&bin).join(f))
            .map_err(|e| RenderError::io(Kind::Game, "copying DXVK into the mirror", e))?;
    }
    Ok(root)
}

/// `from` into `to`: on the way to `keep` (the program's folder) folders are
/// made and their files linked; folders off that way are junctions.
fn mirror_dir(from: &Path, to: &Path, keep: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let mut next = keep.components();
    let here = next.next().map(|c| c.as_os_str().to_os_string());
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            if here.as_deref() == Some(e.file_name().as_os_str()) {
                mirror_dir(&src, &dst, next.as_path())?;
            } else if std::fs::symlink_metadata(&dst).is_err() {
                junction(&src, &dst)?;
            }
        } else if !DXVK.iter().any(|d| dst.file_name().is_some_and(|n| n.eq_ignore_ascii_case(d))) {
            link_file(&src, &dst)?;
        }
    }
    Ok(())
}

/// A hard link to the install's file, or a copy where that can't be (another
/// drive); left alone when it already matches in size and time. Also Momentum's
/// map in our game folder (`install::link_map`).
pub(crate) fn link_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    let a = std::fs::metadata(src)?;
    if let Ok(b) = std::fs::metadata(dst) {
        if a.len() == b.len() && a.modified().ok() == b.modified().ok() {
            return Ok(());
        }
        std::fs::remove_file(dst)?;
    }
    if std::fs::hard_link(src, dst).is_err() {
        std::fs::copy(src, dst)?;
        // The source's time, which the check above compares (a copy on Linux gets the time it was made).
        if let Ok(t) = a.modified() {
            std::fs::File::options().write(true).open(dst)?.set_modified(t)?;
        }
    }
    Ok(())
}

/// A directory junction (no administrator rights needed, unlike a symlink).
fn junction(target: &Path, link: &Path) -> std::io::Result<()> {
    let out = crate::child::command("cmd").arg("/c").arg("mklink").arg("/J").arg(link).arg(target).output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(String::from_utf8_lossy(&out.stdout).trim().to_string()))
    }
}
