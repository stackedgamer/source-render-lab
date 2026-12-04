// The game's files where the game finds them, read only: the map's packed files, our game folder, the install's folders and archives.

use crate::replay::steps::archives::{MapPak, Vpk};
use std::path::{Path, PathBuf};

pub(super) struct GameFiles {
    pak: Option<MapPak>,
    folders: Vec<PathBuf>,
    vpks: Vec<Vpk>,
}

impl GameFiles {
    /// For the map `bsp` of the game in `folder` (cstrike, tf) installed at `install`.
    pub(super) fn open(bsp: &Path, install: &Path, ours: &Path, folder: &str) -> GameFiles {
        let game = install.join(folder);
        let mut folders = vec![ours.to_path_buf()];
        if let Ok(rd) = std::fs::read_dir(game.join("custom")) {
            let mut custom: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            custom.sort();
            folders.extend(custom);
        }
        folders.extend([game.clone(), game.join("download"), install.join("hl2")]);
        // Every archive of the game and of hl2 but the sound ones (models and
        // materials only are looked for).
        let mut vpks = vec![];
        for dir in [&game, &install.join("hl2")] {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            let mut names: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    n.ends_with("_dir.vpk") && !n.contains("sound")
                })
                .collect();
            names.sort();
            vpks.extend(names.iter().filter_map(|p| Vpk::open(p).ok()));
        }
        GameFiles { pak: MapPak::open(bsp), folders, vpks }
    }

    /// A file by its path in the game (forward slashes, any case).
    pub(super) fn read(&self, path: &str) -> Option<Vec<u8>> {
        let path = path.to_ascii_lowercase().replace('\\', "/");
        if let Some(b) = self.pak.as_ref().and_then(|p| p.read(&path)) {
            return Some(b);
        }
        for f in &self.folders {
            if let Ok(b) = std::fs::read(f.join(&path)) {
                return Some(b);
            }
        }
        self.vpks.iter().find_map(|v| v.read(&path))
    }
}
