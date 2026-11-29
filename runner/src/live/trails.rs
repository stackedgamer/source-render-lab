// Path trails and name tags in the open game (docs/trails.md): the trails file written for the viewfinder's layer, written
// again when they change, and the clock told each time, so the layer loads the new one.

use super::clip::Clip;
use super::clock::Clock;
use crate::camera::speed::Timeline;
use crate::error::{Kind, RenderError, Result};
use crate::overlay::Style;
use crate::session::Session;
use crate::Plan;
use std::path::PathBuf;

/// Where the file is: our game folder's data folder (`SRL_CAPTURE_TRAILS` for the viewfinder).
pub(super) fn file(s: &Session) -> PathBuf {
    s.lab.game_dir(&crate::game::profile::CSS).join("data").join("srltrails.txt")
}

/// What the open game draws, and what it was last sent.
pub(super) struct Shown {
    pub(super) trails: Option<crate::trails::Trails>,
    pub(super) tags: Option<Style>,
    /// A race's offsets (ms, the job's order) as last lined up.
    pub(super) offsets: Vec<f64>,
    written: Option<String>,
    /// The clock's `trails` number: 0 none, else one more each time the file changes.
    generation: u32,
}

impl Shown {
    pub(super) fn of(clip: &Clip) -> Shown {
        let s = &clip.settings;
        Shown { trails: s.trails.clone(), tags: s.overlays.tags.clone(), offsets: vec![], written: None, generation: 0 }
    }

    /// Writes the file for these settings on `timeline` (a preview's `times`) and tells the clock, if it changed;
    /// with nothing to draw, removes it and tells the clock there is none.
    pub(super) fn send(&mut self, s: &Session, clip: &Clip, clock: &Clock, timeline: &Timeline) -> Result<()> {
        let Plan::Replay(p) = &clip.plan else { return Ok(()) };
        let names: Vec<String> = p.race.iter().map(|r| r.name.clone()).collect();
        let (w, h) = super::WINDOW;
        let tags = match self.tags.as_ref().filter(|_| names.len() > 1) {
            Some(st) => {
                crate::name_tags::draw(st, &names, &colours(p), w, h).map_err(|e| RenderError::new(Kind::BadJob, e))?
            }
            None => vec![],
        };
        let path = file(s);
        if self.trails.is_none() && tags.is_empty() {
            if self.written.take().is_some() {
                let _ = std::fs::remove_file(&path);
                self.generation = 0;
                clock.send("trails 0");
            }
            return Ok(());
        }
        let starts: Vec<Option<f64>> =
            if p.race.is_empty() { vec![None] } else { p.race.iter().map(|r| Some(r.timer)).collect() };
        let video_len = timeline.video_at(clip.length);
        let text = crate::trails::file(
            self.trails.as_ref(),
            &tags,
            &clip.lined_tracks(&self.offsets),
            &colours(p),
            &starts,
            timeline,
            clip.length,
            video_len,
        );
        if self.written.as_ref() == Some(&text) {
            return Ok(());
        }
        let io = |e| RenderError::io(Kind::Game, "the trails file", e);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(io)?;
        // Renamed into place, so the layer never reads it half written.
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, &text).map_err(io)?;
        std::fs::rename(&tmp, &path).map_err(io)?;
        self.written = Some(text);
        self.generation = self.generation.max(1) + 1;
        clock.send(&format!("trails {}", self.generation));
        Ok(())
    }
}

/// Each runner's colour (one replay: white), as a render's.
fn colours(p: &crate::replay::render::ReplayPlan) -> Vec<[u8; 3]> {
    if p.race.is_empty() {
        vec![[255; 3]]
    } else {
        p.race.iter().map(|r| r.colour).collect()
    }
}
