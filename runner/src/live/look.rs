// The look effects in the open game: the viewfinder's layer has room for all of them and reads their strengths
// from a file it looks at again when it changes (capture/src/depth/look.rs `now`), so a change shows at once.

use crate::error::{Kind, RenderError, Result};
use crate::game::profile::Profile;
use crate::session::Session;
use crate::settings::Look;
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Where the file is: our game folder's data folder.
pub(super) fn file(s: &Session, game: &'static Profile) -> PathBuf {
    s.lab.game_dir(game).join("data").join("srllook.txt")
}

/// The variables the game starts with for the look: all effects' room (the
/// map's sun even with no light shafts yet, and its open-sky grid even with no
/// weather, so they can be turned on), the
/// clock's field of view, the file, and the settings' own values.
pub(super) fn start_env(
    s: &Session,
    game: &'static Profile,
    map: &str,
    settings: &Settings,
    e: &mut BTreeMap<String, String>,
) {
    e.insert("SRL_CAPTURE_VIEWFINDER".into(), "1".into());
    e.insert("SRL_CLOCK_FOV".into(), "1".into());
    let sun = crate::game::install::map_file(&s.lab, game, map).and_then(|f| crate::game::sun::map_sun(&f));
    if let Some(sun) = &sun {
        let [x, y, z] = sun.toward;
        e.insert("SRL_CAPTURE_SHAFTS_SUN".into(), format!("{x:.5} {y:.5} {z:.5}"));
    }
    let _ = crate::game::launch::look_env(s, game, map, settings, |k, v| {
        e.insert(k.into(), v);
    });
    if !e.contains_key("SRL_CAPTURE_OPEN_SKY") {
        crate::game::launch::open_sky_env(s, game, map, |k, v| _ = e.insert(k.into(), v));
    }
    let path = file(s, game);
    if write(s, game, map, &settings.look).is_ok() {
        e.insert("SRL_CAPTURE_LOOK_FILE".into(), path.display().to_string());
    }
}

/// Writes the look's values for the open game (renamed into place, so it's never read half written).
pub(super) fn write(s: &Session, game: &'static Profile, map: &str, look: &Look) -> Result<()> {
    let settings = Settings { look: look.clone(), ..Settings::default() };
    let mut text = String::new();
    let _ = crate::game::launch::look_env(s, game, map, &settings, |k, v| {
        if k.starts_with("SRL_CAPTURE_") {
            text.push_str(&format!("{k}={v}\n"));
        }
    });
    let path = file(s, game);
    let io = |e| RenderError::io(Kind::Game, "the look file", e);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(io)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).map_err(io)?;
    std::fs::rename(&tmp, &path).map_err(io)
}
