// Why a job or render can't go on: a short code for the app and a message for people.

use crate::game::profile::Profile;
use std::fmt;

/// The codes the app and the results file see (docs/runner.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    MissingMap,
    MissingInput,
    NotADemo,
    NotAReplay,
    ReplayWithoutMap,
    ReplayRateUnknown,
    BadRange,
    NoPlayer,
    PlayerNotAlive,
    Encoder,
    Game,
    Audio,
    AlreadyRunning,
    Install,
    Output,
    BadJob,
    Internal,
    Stopped,
}

impl Kind {
    pub fn code(self) -> &'static str {
        match self {
            Kind::MissingMap => "missing_map",
            Kind::MissingInput => "missing_input",
            Kind::NotADemo => "not_a_demo",
            Kind::NotAReplay => "not_a_replay",
            Kind::ReplayWithoutMap => "replay_without_map",
            Kind::ReplayRateUnknown => "replay_rate_unknown",
            Kind::BadRange => "bad_range",
            Kind::NoPlayer => "no_player",
            Kind::PlayerNotAlive => "player_not_alive",
            Kind::Encoder => "encoder",
            Kind::Game => "game",
            Kind::Audio => "audio",
            Kind::AlreadyRunning => "already_running",
            Kind::Install => "install",
            Kind::Output => "output",
            Kind::BadJob => "bad_job",
            Kind::Internal => "internal",
            Kind::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderError {
    pub kind: Kind,
    pub message: String,
    /// missing_map: the map's name and game, so the app can offer to download it.
    pub map: Option<String>,
    pub game: Option<&'static Profile>,
}

impl RenderError {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        RenderError { kind, message: message.into(), map: None, game: None }
    }

    pub fn missing_map(game: &'static Profile, map: &str, message: impl Into<String>) -> Self {
        RenderError { kind: Kind::MissingMap, message: message.into(), map: Some(map.to_string()), game: Some(game) }
    }

    pub fn stopped() -> Self {
        RenderError::new(Kind::Stopped, "stopped by the user")
    }

    /// A file that couldn't be read or written, as a message for people.
    pub fn io(kind: Kind, what: &str, e: std::io::Error) -> Self {
        RenderError::new(kind, format!("{what}: {e}"))
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RenderError {}

pub type Result<T> = std::result::Result<T, RenderError>;
