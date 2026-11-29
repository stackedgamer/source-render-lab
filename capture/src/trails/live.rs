// Trails and name tags in the live viewfinder (docs/trails.md): the runner writes the file again when they change and
// the clock says so; each frame's moment comes from the clock, the paused one or a preview's video time.

use super::{Trails, parse};
use crate::DeviceData;
use crate::clock_link::{Moment, live_moment};

impl Trails {
    /// The viewfinder's frame: the file loaded again if the clock has a new one, and the game seconds to draw at
    /// (None: nothing to draw, or the moment isn't known).
    pub(crate) unsafe fn live(&mut self, dd: &DeviceData) -> Option<f64> {
        let (moment, file) = live_moment();
        if file != self.loaded {
            self.loaded = file;
            let paths = if file == 0 {
                Ok(super::Paths::none())
            } else {
                let path = std::env::var("SRL_CAPTURE_TRAILS").unwrap_or_default();
                std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}")).and_then(|t| parse(&t))
            };
            match paths {
                Ok(p) => {
                    let n: usize = p.runners.iter().map(|r| r.points.len()).sum();
                    log!("trails: file {file}: {} runners, {n} points", p.runners.len());
                    // The last frames may still read the old buffer.
                    let _ = dd.d.device_wait_idle();
                    if let Err(e) = self.replace(dd, p) {
                        log!("trails: left out: {e}");
                        let _ = self.replace(dd, super::Paths::none());
                    }
                }
                Err(e) => log!("trails: file {file} left out: {e}"),
            }
        }
        match moment {
            Moment::Game(g) => Some(g),
            Moment::Video(v) => Some(self.game_at(v)),
            Moment::Unknown => None,
        }
    }
}
