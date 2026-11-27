// The media a project uses: files (with where a render came from) and titles made in the editor.

use super::Title;
use crate::time::{Rate, Time};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct MediaId(pub u32);

/// A file the project uses, or a title made in the editor (no file).
#[derive(Clone, PartialEq, Debug)]
pub struct Media {
    pub id: MediaId,
    pub path: PathBuf,
    pub duration: Time,
    pub rate: Rate,
    /// 0 × 0 for sound-only files (music).
    pub width: u32,
    pub height: u32,
    pub video: bool,
    pub audio: bool,
    pub origin: Option<Origin>,
    /// A title: text, no file. Each title clip has its own.
    pub title: Option<Title>,
}

impl Media {
    pub fn name(&self) -> String {
        if let Some(t) = &self.title {
            return t.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("Title").trim().to_string();
        }
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// What a render was made from, so a part can later be rendered again (slow
/// motion at a high frame rate, other settings).
#[derive(Clone, PartialEq, Debug)]
pub struct Origin {
    pub recording: PathBuf,
    /// The part of the recording, in its own units (seconds, or ticks for demos).
    pub start: f64,
    pub end: f64,
    /// The job's settings as the runner reads them (a job file's job).
    pub job: serde_json::Value,
}
