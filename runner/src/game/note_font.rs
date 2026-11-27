// The live viewfinder's note (clock/srl_clock_live.h) in a readable size: the game's client font list with its DebugOverlay font made larger, written into our game folder at every start.

use crate::replay::steps::archives::Vpk;
use std::path::Path;

/// The note's height in the game's font units (stock: 14, too small to read at 720p).
const NOTE_TALL: u32 = 28;
const FILE: &str = "resource/clientscheme.res";

/// The client font list the game would load from the install: the player's own custom folders
/// first (their HUD, `gameinfo.txt`), then the stock archive. None for games without one here.
fn stock(game_folder: &str, install: &Path) -> Option<String> {
    let folder = install.join(game_folder);
    let mut custom: Vec<_> =
        std::fs::read_dir(folder.join("custom")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    custom.sort();
    if let Some(text) = custom.iter().find_map(|d| std::fs::read(d.join(FILE)).ok()) {
        return Some(String::from_utf8_lossy(&text).into_owned());
    }
    let vpk = match game_folder {
        "cstrike" => "cstrike_pak_dir.vpk",
        "tf" => "tf2_misc_dir.vpk",
        _ => return None,
    };
    let bytes = Vpk::open(&folder.join(vpk)).ok()?.read(FILE)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `text` with every `"tall"` inside the DebugOverlay font set to `tall`; None when it has no such font.
fn with_note_tall(text: &str, tall: u32) -> Option<String> {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut found, mut depth, mut inside) = (false, 0i32, false);
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        if !inside && depth == 2 && t.trim_matches('"').eq_ignore_ascii_case("DebugOverlay") {
            (found, inside) = (true, true);
        }
        let mut line = line.to_string();
        if inside && t.to_ascii_lowercase().starts_with("\"tall\"") {
            let indent = &line[..line.len() - line.trim_start().len()];
            // A condition after the value ([$X360]) stays.
            let cond = t.find('[').map(|i| format!(" {}", &t[i..])).unwrap_or_default();
            let end = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
            line = format!("{indent}\"tall\"\t\t\"{tall}\"{cond}{end}");
        }
        depth += t.matches('{').count() as i32 - t.matches('}').count() as i32;
        if inside && depth <= 2 && t.contains('}') {
            inside = false;
        }
        out += &line;
    }
    found.then_some(out)
}

/// Writes our client font list (the note larger) into `game_dir`, or removes an old one when the
/// stock list can't be read, so the game never keeps a stale copy. Renders don't draw that font.
pub fn write(game_folder: &str, install: &Path, game_dir: &Path) {
    let path = game_dir.join(FILE);
    match stock(game_folder, install).and_then(|t| with_note_tall(&t, NOTE_TALL)) {
        Some(text) => {
            if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) {
                let _ = std::fs::create_dir_all(game_dir.join("resource"));
                let _ = std::fs::write(&path, text);
            }
        }
        None => {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_debug_overlay_font_grows() {
        let text = "Scheme\r\n{\r\n\tFonts\r\n\t{\r\n\t\tBudgetLabel\r\n\t\t{\r\n\t\t\t\"1\"\r\n\t\t\t{\r\n\t\t\t\t\"tall\"\t\t\"14\"\r\n\t\t\t}\r\n\t\t}\r\n\t\tDebugOverlay\r\n\t\t{\r\n\t\t\t\"1\"\r\n\t\t\t{\r\n\t\t\t\t\"name\"\t\t\"Courier New\"\r\n\t\t\t\t\"tall\"\t\t\"14\"\r\n\t\t\t\t\"tall\"\t\"20\" [$X360]\r\n\t\t\t}\r\n\t\t}\r\n\t\tAfter\r\n\t\t{\r\n\t\t\t\"1\"\r\n\t\t\t{\r\n\t\t\t\t\"tall\"\t\t\"9\"\r\n\t\t\t}\r\n\t\t}\r\n\t}\r\n}\r\n";
        let out = with_note_tall(text, 28).unwrap();
        let talls: Vec<&str> = out.lines().filter(|l| l.contains("\"tall\"")).map(str::trim).collect();
        assert_eq!(
            talls,
            ["\"tall\"\t\t\"14\"", "\"tall\"\t\t\"28\"", "\"tall\"\t\t\"28\" [$X360]", "\"tall\"\t\t\"9\""]
        );
        assert_eq!(out.lines().count(), text.lines().count());
        assert!(out.ends_with("}\r\n"));
        assert!(with_note_tall("Scheme\n{\n}\n", 28).is_none());
    }
}
