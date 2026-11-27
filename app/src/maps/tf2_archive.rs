// TF2 maps from the TF2 map archive (maps.mevl2.duckdns.org): plain .bsp files by name, no list or checksum.

use super::fastdl::valid_name;
use super::plain::{head_size, Expect};
use std::path::{Path, PathBuf};

const SITE: &str = "https://maps.mevl2.duckdns.org";

#[derive(Clone, Debug)]
pub struct Entry {
    pub size: u64,
}

/// Whether the archive has `map`, by asking for its size (it allows 3 requests a second).
pub fn lookup(map: &str) -> Result<Option<Entry>, String> {
    if !valid_name(map) {
        return Ok(None);
    }
    Ok(head_size(&format!("{SITE}/{map}.bsp"))?.map(|size| Entry { size }))
}

/// Downloads `map` into maps_dir/<map>.bsp; it must be the listed size and a
/// map file (starts with VBSP).
pub fn download(maps_dir: &Path, map: &str, e: &Entry, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    if !valid_name(map) {
        return Err("not a valid map name".into());
    }
    let want = Expect { size: Some(e.size), sha1: None, magic: b"VBSP" };
    super::plain::download(&format!("{SITE}/{map}.bsp"), maps_dir, &format!("{map}.bsp"), &want, progress)
}
