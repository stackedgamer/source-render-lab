// Momentum maps from Momentum's own site: the map's current version, checked against its SHA-1 (momentum/api.rs).

use super::fastdl::valid_name;
use super::plain::{head_size, Expect};
use crate::momentum::api;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Entry {
    pub file: api::MapFile,
    pub size: u64,
}

/// The map on Momentum's site, with its file's size.
pub fn lookup(map: &str) -> Result<Option<Entry>, String> {
    let Some(file) = api::map(map)?.and_then(|m| m.file) else { return Ok(None) };
    let size = head_size(&file.url)?.ok_or("Momentum lists the map but its file is gone")?;
    Ok(Some(Entry { file, size }))
}

pub fn download(maps_dir: &Path, map: &str, e: &Entry, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    if !valid_name(map) {
        return Err("not a valid map name".into());
    }
    let want = Expect { size: Some(e.size), sha1: Some(&e.file.sha1), magic: b"VBSP" };
    super::plain::download(&e.file.url, maps_dir, &format!("{map}.bsp"), &want, progress)
}
