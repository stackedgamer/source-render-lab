// Everything about the game process: finding it, starting it, talking to it, and turning its output into a file.

pub mod elevation;
pub mod encoder;
pub mod install;
pub mod launch;
pub mod map_entities;
pub mod mirror;
pub mod mux;
pub mod note_font;
pub mod player_models;
pub mod profile;
pub mod rcon;
pub mod sky_camera;
pub mod sun;
pub mod video;
pub mod video_registry;
pub mod window_size;

use crate::error::{Kind, RenderError, Result};
use crate::session::Session;
use std::time::Duration;

/// rcon during a render: a failure is a game error, a stop is a stop.
pub fn rcon(s: &Session, cmds: &[&str]) -> Result<String> {
    rcon::rcon(cmds, Duration::from_secs(90), &|| s.stopped()).map_err(|e| {
        if s.stopped() {
            RenderError::stopped()
        } else {
            RenderError::new(Kind::Game, format!("rcon failed: {e}"))
        }
    })
}
