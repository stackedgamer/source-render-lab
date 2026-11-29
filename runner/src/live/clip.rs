// The clip the live viewfinder is open on: its plan as a render's, the followed player's ticks, and the camera files.

use crate::camera::path::Follow;
use crate::camera::{Camera, CameraKey, Preset, Speed};
use crate::demo::net::Demo;
use crate::error::{Kind, RenderError, Result};
use crate::overlay::data::Track;
use crate::session::Session;
use crate::Plan;
use std::path::{Path, PathBuf};

/// The clip's source, as far as moving and following it go.
pub(super) struct Clip {
    pub(super) plan: Plan,
    pub(super) settings: crate::settings::Settings,
    pub(super) length: f64,
    /// The followed player's ticks (a race: each runner's, the job's order) and the tick each is on at the clip's start.
    tracks: Vec<(Track, f64)>,
    pub(super) entity: usize,
}

impl Clip {
    /// Runner k's ticks (one player: k 0).
    pub(super) fn follow(&self, k: usize) -> Result<Follow<'_>> {
        let (track, clip_start) =
            self.tracks.get(k).ok_or_else(|| RenderError::new(Kind::BadJob, format!("no runner {}", k + 1)))?;
        let pos = track.pos.as_ref().ok_or_else(|| RenderError::new(Kind::Internal, "no positions to follow"))?;
        Ok(Follow { pos, first: track.first, clip_start: *clip_start, tickrate: track.tickrate })
    }

    fn follows(&self) -> Result<Vec<Follow<'_>>> {
        (0..self.tracks.len()).map(|k| self.follow(k)).collect()
    }

    /// Where runner k's feet are at the clip's time `t`, from its recorded ticks.
    pub(super) fn feet(&self, k: usize, t: f64) -> Result<[f64; 3]> {
        let f = self.follow(k)?;
        let x = (f.clip_start - f.first as f64 + t * f.tickrate).clamp(0.0, (f.pos.len().max(1) - 1) as f64);
        let (i, u) = (x.floor() as usize, x.fract());
        let j = (i + 1).min(f.pos.len() - 1);
        Ok([0, 1, 2].map(|c| f.pos[i][c] + (f.pos[j][c] - f.pos[i][c]) * u))
    }

    /// Each runner's ticks and its tick at the clip's start, a race lined up with these offsets (ms, the job's
    /// order; none: as the check lined it up), as `srl_replay_line_up` moves them.
    pub(super) fn lined_tracks(&self, offsets_ms: &[f64]) -> Vec<(Track, f64)> {
        let race = match &self.plan {
            Plan::Replay(p) => &p.race[..],
            _ => &[],
        };
        self.tracks
            .iter()
            .enumerate()
            .map(|(k, (t, at))| {
                let moved = match (race.get(k), offsets_ms.get(k)) {
                    (Some(r), Some(&ms)) => r.offset_by(ms) - r.start,
                    _ => 0.0,
                };
                (t.clone(), at + moved)
            })
            .collect()
    }

    pub(super) fn rate(&self) -> f64 {
        self.tracks[0].0.tickrate
    }

    /// The tick (replay frame or demo tick) of the clip's time `t`.
    pub(super) fn tick(&self, t: f64) -> i64 {
        let start = match &self.plan {
            Plan::Replay(p) => p.start_frame as i64,
            Plan::Demo(p) => p.start,
            Plan::Momentum(_) => 0,
        };
        start + (t.clamp(0.0, self.length) * self.rate()).round() as i64
    }

    pub(super) fn demo(&self) -> Option<&crate::demo::render::DemoPlan> {
        match &self.plan {
            Plan::Demo(p) => Some(p),
            _ => None,
        }
    }
}

pub(super) fn prepare(s: &mut Session, job_file: &Path) -> Result<Clip> {
    let bad = |m: String| RenderError::new(Kind::BadJob, m);
    let (_, jobs) = crate::jobs::file::load(job_file).map_err(bad)?;
    let job = jobs.into_iter().next().ok_or_else(|| bad("no job to open".into()))?;
    let mut settings = job.settings.clone().map_err(bad)?;
    // Checked as with camera keys, so a demo finds the player the camera goes round (SourceTV: drawn in chase mode).
    settings.camera = Camera { keys: vec![CameraKey::new(0.0, Preset::Chase)] };
    settings.speed = Speed::default();
    let plan = crate::jobs::run::check_job(s, &job, &settings)?;
    let (tracks, entity) = match &plan {
        Plan::Replay(p) => {
            let t = crate::replay::race::tracks(p).map_err(|e| RenderError::new(Kind::NotAReplay, e))?;
            (t, crate::replay::render::BOT_ENTITY)
        }
        Plan::Demo(p) => {
            let demo = Demo::open(&p.input).map_err(|e| RenderError::new(Kind::NotADemo, e))?;
            let t = Track::from_demo(&demo, p.start, p.end, p.follow_entity)
                .map_err(|e| RenderError::new(Kind::NotADemo, e))?;
            let entity =
                p.camera_entity.ok_or_else(|| RenderError::new(Kind::NoPlayer, "no player to follow in this demo"))?;
            (vec![crate::overlay::data::one_follow(t)], entity)
        }
        Plan::Momentum(_) => return Err(bad("the live camera doesn't work in Momentum Mod yet".into())),
    };
    let length = plan.seconds();
    Ok(Clip { plan, settings, length, tracks, entity })
}

impl Clip {
    pub(super) fn track_map(&self) -> String {
        match &self.plan {
            Plan::Replay(p) => p.map.clone(),
            Plan::Demo(p) => p.map.clone(),
            Plan::Momentum(p) => p.what(),
        }
    }
}

/// The camera and speed files for the clip, as a render writes them.
pub(super) fn write_files(
    clip: &Clip,
    dir: &Path,
    camera: &Camera,
    speed: &Speed,
) -> Result<(PathBuf, PathBuf, crate::camera::speed::Timeline)> {
    let timeline = speed.timeline(clip.length);
    let video_len = timeline.video_at(clip.length);
    // No keys: the player's own view all the way.
    let own = Camera { keys: vec![CameraKey::new(0.0, Preset::FirstPerson)] };
    let camera = &camera.with_freezes(speed);
    let camera = if camera.is_on() { camera } else { &own };
    let text = crate::camera::path::path_file(camera, &timeline, &clip.follows()?, clip.entity, video_len);
    let io = |e| RenderError::io(Kind::Output, "the live camera file", e);
    let (cam, spd) = (dir.join("camera.txt"), dir.join("speed.txt"));
    std::fs::write(&cam, text).map_err(io)?;
    let speed_text =
        if speed.is_on() { timeline.clock_file(speed, video_len) } else { format!("0 1\n{video_len:.4} 1\n") };
    std::fs::write(&spd, speed_text).map_err(io)?;
    Ok((cam, spd, timeline))
}
