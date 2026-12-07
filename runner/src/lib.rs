// The job runner: renders replays and demos with the game from a job file; the app runs it in-process.

pub mod camera;
pub mod child;
pub mod colour;
pub mod demo;
pub mod error;
pub mod events;
pub mod game;
pub mod jobs;
pub mod live;
pub mod map_geometry;
pub mod momentum;
pub mod name_tags;
pub mod overlay;
pub mod overview;
pub mod replay;
pub mod session;
pub mod settings;
pub mod trails;
pub mod weather;

use std::path::{Path, PathBuf};

/// What a finished render wrote.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub files: Vec<PathBuf>,
    pub frames: u64,
    pub encoder: Option<String>,
}

/// A checked job: what will be rendered.
#[derive(Clone, Debug)]
pub enum Plan {
    Replay(replay::render::ReplayPlan),
    Demo(Box<demo::render::DemoPlan>),
    Momentum(momentum::render::MomPlan),
}

impl Plan {
    pub fn frames(&self) -> u64 {
        match self {
            Plan::Replay(p) => p.frames,
            Plan::Demo(p) => p.frames,
            Plan::Momentum(p) => p.frames,
        }
    }

    pub fn seconds(&self) -> f64 {
        match self {
            Plan::Replay(p) => p.seconds,
            Plan::Demo(p) => p.seconds,
            Plan::Momentum(p) => p.seconds,
        }
    }

    pub fn warnings(&self) -> Vec<String> {
        match self {
            Plan::Replay(p) => p.notes.clone(),
            Plan::Momentum(p) => p.warnings.clone(),
            Plan::Demo(p) => p.warnings.clone(),
        }
    }

    /// A line for people: what will be rendered.
    pub fn what(&self) -> String {
        match self {
            Plan::Replay(p) => p.what(),
            Plan::Demo(p) => p.what(),
            Plan::Momentum(p) => p.what(),
        }
    }

    pub fn info(&self) -> events::FileInfo {
        match self {
            Plan::Replay(p) => p.info(),
            Plan::Demo(p) => p.info(),
            Plan::Momentum(p) => p.info(),
        }
    }

    pub fn follow(&self) -> Option<events::Follow> {
        match self {
            Plan::Replay(_) | Plan::Momentum(_) => None,
            Plan::Demo(p) => p.follow.clone(),
        }
    }

    /// Renders it. A stopped or failed render leaves no half-written files
    /// next to the output (a finished one has already removed them).
    pub fn render(
        &self,
        s: &mut session::Session,
        settings: &settings::Settings,
        log: &Path,
    ) -> error::Result<Rendered> {
        let made = match self {
            Plan::Replay(p) => replay::render::render(s, p, settings, log),
            Plan::Demo(p) => demo::render::render(s, p, settings, log),
            Plan::Momentum(p) => momentum::render::render(s, p, settings, log),
        };
        if made.is_err() {
            self.remove_partial();
        }
        made
    }

    /// The layer's video, its lossless copy (hash mode) and, for Momentum,
    /// the clock's wav (removed before every such render, so only this one's).
    pub fn remove_partial(&self) {
        let (out, momentum) = match self {
            Plan::Replay(p) => (&p.out, false),
            Plan::Demo(p) => (&p.out, false),
            Plan::Momentum(p) => (&p.out, true),
        };
        let stem = out.with_extension("").display().to_string();
        let mut partial = vec![".video.mkv", ".ll.mkv"];
        if momentum {
            partial.push(".wav");
        }
        for suffix in partial {
            let _ = std::fs::remove_file(format!("{stem}{suffix}"));
        }
    }
}
