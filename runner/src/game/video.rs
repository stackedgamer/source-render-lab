// The game's picture settings for one render: the video config file, the detail level, and the display commands.

use crate::settings::Settings;
use std::path::Path;

/// How much of the game's detail a render draws. Both are the game's best
/// picture: 16x anisotropic filtering, full-size textures, the most detailed
/// models at any distance, water that reflects everything, the map's own
/// colour correction. Fast draws shadows of players and objects as simple
/// round blobs instead of their shapes, about 6% quicker (lego, 2026-11-21:
/// 76 against 71.5 fps); the rest costs nothing measurable (docs/game-folder.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Maximum,
    Fast,
}

impl Detail {
    pub const NAMES: [&'static str; 2] = ["maximum", "fast"];

    pub fn parse(name: &str) -> Option<Detail> {
        match name {
            "maximum" => Some(Detail::Maximum),
            "fast" => Some(Detail::Fast),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        Detail::NAMES[self as usize]
    }

    /// Shadows rendered into textures (the shapes of players and objects).
    fn shadow_shapes(self) -> &'static str {
        if self == Detail::Maximum {
            "1"
        } else {
            "0"
        }
    }
}

// Only this folder's game uses these (css/cstrike, its own
// videoconfig_linux.cfg); the player's own game is never touched.
// Antialiasing is its own setting: the game reads ScreenMSAA only when it
// starts and saves 0 when it quits; changing mat_antialias live does nothing
// (docs/game-folder.md).
const VIDEOCONFIG: &[(&str, &str)] = &[
    ("mat_forceaniso", "16"),
    ("mat_trilinear", "1"),
    ("mat_picmip", "0"),
    ("r_rootlod", "0"),
    ("ShadowDepthTexture", "1"),
    ("r_waterforceexpensive", "1"),
    ("r_waterforcereflectentities", "1"),
    ("mat_specular", "1"),
    ("mat_bumpmap", "1"),
    ("mat_parallaxmap", "1"),
    ("r_lightmap_bicubic", "1"),
    ("mat_colorcorrection", "1"),
    ("MotionBlur", "0"),
];

/// Console commands after the cfg, for what can change live (and on Windows,
/// where the video config is in the registry, the only way). Changing the
/// texture filtering live during a demo stalls the game (2026-11-21); these
/// match the video config, so on Linux they change nothing.
const LIVE: &[&str] = &[
    "mat_forceaniso 16",
    "mat_trilinear 1",
    "r_rootlod 0",
    "mat_picmip 0",
    "r_lod 0",
    "r_waterforceexpensive 1",
    "r_waterforcereflectentities 1",
    "mat_colorcorrection 1",
    "mat_motion_blur_enabled 0",
];

/// Momentum Mod's picture levels (its cfg/*_level_*_pc.kv), the highest, written
/// into this folder's copy of the player's video.txt.
const MOMENTUM_LEVELS: &[(&str, &str)] = &[
    ("cpu_level", "2"),
    ("gpu_level", "3"),
    ("mem_level", "2"),
    ("gpu_mem_level", "2"),
    ("csm_quality_level", "3"),
    ("mat_forceaniso", "16"),
];

/// This render's video config: the best picture, the detail's shadows, MSAA (the game reads it only at launch) and HDR.
fn video_values(detail: Detail, msaa: u32, hdr: bool) -> Vec<(&'static str, String)> {
    let mut values: Vec<(&str, String)> = VIDEOCONFIG.iter().map(|(k, v)| (*k, v.to_string())).collect();
    values.push(("r_shadowrendertotexture", detail.shadow_shapes().to_string()));
    for (k, v) in [("ScreenMSAA", msaa), ("ScreenMSAAQuality", 0), ("mat_antialias", msaa), ("mat_aaquality", 0)] {
        values.push((k, v.to_string()));
    }
    values.push(("mat_hdr_level", if hdr { "2" } else { "0" }.to_string()));
    values
}

/// Writes this render's video config where the game reads it: videoconfig_linux.cfg from the base one on Linux, our
/// folder's own registry key on Windows. Games without a base one (Momentum) keep their own.
pub fn write_videoconfig(game_dir: &Path, detail: Detail, msaa: u32, hdr: bool) -> Result<(), String> {
    let base = game_dir.join("videoconfig_linux.base.cfg");
    let Ok(mut text) = std::fs::read_to_string(&base) else { return Ok(()) };
    let values = video_values(detail, msaa, hdr);
    if cfg!(windows) {
        return crate::game::video_registry::write(game_dir, &values);
    }
    for (k, v) in values {
        text = set_value(&text, k, &v);
    }
    std::fs::write(game_dir.join("videoconfig_linux.cfg"), text).map_err(|e| format!("writing the video config: {e}"))
}

/// The detail's one live difference (Momentum adds it to its own commands).
pub fn detail_command(d: Detail) -> String {
    format!("r_shadowrendertotexture {}", d.shadow_shapes())
}

/// Replaces every `"key" "value"` line (any indentation), or adds one before the closing brace.
fn set_value(text: &str, key: &str, value: &str) -> String {
    let line = format!("\t\"{key}\"\t\t\"{value}\"");
    let quoted = format!("\"{key}\"");
    let mut found = false;
    let lines: Vec<String> = text
        .split('\n')
        .map(|l| {
            let t = l.trim_start();
            let rest = t.strip_prefix(&quoted);
            match rest {
                Some(r) if r.starts_with(char::is_whitespace) && r.trim_start().starts_with('"') => {
                    found = true;
                    // Keep anything after the value (as the pattern only replaced the pair).
                    let after = r.trim_start()[1..].split_once('"').map(|(_, a)| a).unwrap_or("");
                    format!("{line}{after}")
                }
                _ => l.to_string(),
            }
        })
        .collect();
    let out = lines.join("\n");
    if found {
        out
    } else {
        out.replacen("\n}", &format!("\n{line}\n}}"), 1)
    }
}

/// Momentum's video.txt (copied from the player's) with the highest levels.
pub fn momentum_levels(video_txt: &Path, volumetrics: bool) {
    let Ok(mut text) = std::fs::read_to_string(video_txt) else { return };
    for (k, v) in MOMENTUM_LEVELS {
        // The player's own choice (setting.) wins over what the game detected (setauto.).
        text = set_value(&text, &format!("setting.{k}"), v);
    }
    // Without volumetrics in the map their level changes nothing but the time
    // each frame takes; with them it stays the player's.
    if !volumetrics {
        text = set_value(&text, "setting.volumetrics_quality_level", "0");
    }
    let _ = std::fs::write(video_txt, text);
}

/// Console commands after the cfg: the detail, HUD and viewmodel if asked
/// for, then the settings' own commands.
pub fn display_commands(s: &Settings) -> String {
    let mut c: Vec<String> = LIVE.iter().map(|x| x.to_string()).collect();
    c.push(detail_command(s.detail));
    if s.hud {
        c.push("cl_drawhud 1".into());
    }
    if s.viewmodel {
        c.push("r_drawviewmodel 1".into());
    }
    // A camera away from the eye shows the followed player's body.
    if s.camera.is_on() {
        c.push("cl_first_person_uses_world_model 1".into());
    }
    c.extend(s.commands.iter().cloned());
    c.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn momentum_volumetrics_off_only_when_asked() {
        let f = std::env::temp_dir().join(format!("srl-video-{}.txt", std::process::id()));
        let player = "\"config\"\n{\n\t\"setauto.volumetrics_quality_level\"\t\t\"3\"\n}\n";
        std::fs::write(&f, player).unwrap();
        momentum_levels(&f, true);
        assert!(!std::fs::read_to_string(&f).unwrap().contains("setting.volumetrics_quality_level"));
        std::fs::write(&f, player).unwrap();
        momentum_levels(&f, false);
        assert!(std::fs::read_to_string(&f).unwrap().contains("\t\"setting.volumetrics_quality_level\"\t\t\"0\"\n"));
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn msaa_is_always_written() {
        // The registry keeps the last render's 8x: 0 must be written too.
        let off = video_values(Detail::Maximum, 0, true);
        assert!(off.contains(&("ScreenMSAA", "0".into())) && off.contains(&("mat_hdr_level", "2".into())));
        assert!(video_values(Detail::Maximum, 4, false).contains(&("ScreenMSAA", "4".into())));
    }

    #[test]
    fn sets_or_adds_values() {
        let text = "\"VideoConfig\"\n{\n\t\"setting.x\"\t\t\"1\"\n\t\"ScreenMSAA\"\t\t\"0\"\n}\n";
        let t = set_value(text, "ScreenMSAA", "4");
        assert!(t.contains("\t\"ScreenMSAA\"\t\t\"4\"\n}"), "{t}");
        let t = set_value(&t, "mat_hdr_level", "2");
        assert!(t.ends_with("\t\"mat_hdr_level\"\t\t\"2\"\n}\n"), "{t}");
    }
}
