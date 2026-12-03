// Windows: the game reads its video config from the registry, under a key named after the folder it runs from
// (`-game`), so our folder has its own key, apart from the player's game: the render's values are written there,
// as videoconfig_linux.cfg is on Linux.

use std::path::Path;
use std::process::Stdio;

/// `Source\<the -game folder's full path>\Settings` (seen on Windows 11, 2026-12-03: `Source\C:\...\css\cstrike`).
fn key(game_dir: &Path) -> String {
    let folder = game_dir.display().to_string().replace('/', "\\");
    format!(r"HKCU\Software\Valve\Source\{}\Settings", folder.trim_end_matches('\\'))
}

/// Writes `values` into the key as DWORDs.
pub fn write(game_dir: &Path, values: &[(&str, String)]) -> Result<(), String> {
    let key = key(game_dir);
    for (name, value) in values {
        let ok = crate::child::command("reg")
            .args(["add", &key, "/v", name, "/t", "REG_DWORD", "/d", value, "/f"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err(format!("couldn't write {name} into {key}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_the_folders_path() {
        assert_eq!(key(Path::new(r"C:\lab\css\cstrike")), r"HKCU\Software\Valve\Source\C:\lab\css\cstrike\Settings");
        assert_eq!(key(Path::new("C:/lab/css/cstrike/")), r"HKCU\Software\Valve\Source\C:\lab\css\cstrike\Settings");
    }
}
