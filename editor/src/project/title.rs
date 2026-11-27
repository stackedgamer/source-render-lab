// Titles: text made in the editor, in the overlays' look, as media without a file.

use super::{Media, MediaId};
use crate::time::{Rate, Time};
pub use srl_runner::overlay::Style;
use std::path::PathBuf;

/// Text over the video in the overlays' look (font, size, colour, outline, box, place).
#[derive(Clone, PartialEq, Debug)]
pub struct Title {
    pub text: String,
    /// Its `style` field (the overlays' looks) is unused.
    pub style: Style,
}

impl Title {
    /// White Play text with an outline, in the middle.
    pub fn new(text: &str) -> Title {
        let style = Style { y: 0.5, ..Style::default_for(srl_runner::overlay::Which::Speed) };
        Title { text: text.into(), style }
    }
}

/// A title is a still 24 hours long whose clips start in its middle, so they
/// can be lengthened either way and always have room for crossfades.
pub const TITLE_LONG: f64 = 24.0 * 3600.0;

impl Media {
    /// A title's media, at the project's frame rate.
    pub fn of_title(title: Title, rate: Rate) -> Media {
        Media {
            id: MediaId(0),
            path: PathBuf::new(),
            duration: Time::from_secs(TITLE_LONG),
            rate,
            width: 0,
            height: 0,
            video: false,
            audio: false,
            origin: None,
            title: Some(title),
        }
    }
}
