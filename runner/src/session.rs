// One run's context: where the project is, where events go, the stop flag, and what is kept between jobs.

use crate::demo::players::Players;
use crate::error::{RenderError, Result};
use crate::events::Event;
use crate::game::profile::Profile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// The project's folders.
#[derive(Clone, Debug)]
pub struct Lab {
    pub root: PathBuf,
}

/// `p` in full with links followed, as `canonicalize`, but on Windows without
/// the `\\?\` prefix it adds there: these paths go to the game (`-game`), the
/// Vulkan loader and ffmpeg, which aren't all known to take it.
pub fn full_path(p: &Path) -> std::io::Result<PathBuf> {
    let full = p.canonicalize()?;
    if cfg!(windows) {
        if let Some(plain) = full.to_str().and_then(without_verbatim) {
            return Ok(PathBuf::from(plain));
        }
    }
    Ok(full)
}

/// Writes `bytes` to `path` through a temporary file beside it and a rename:
/// a crash leaves the old file or the new one, never half of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// `\\?\C:\x` as `C:\x`, `\\?\UNC\host\share` as `\\host\share`; None if `s` has no such prefix.
fn without_verbatim(s: &str) -> Option<String> {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{rest}"));
    }
    s.strip_prefix(r"\\?\").map(str::to_string)
}

impl Lab {
    pub fn new(root: &Path) -> Lab {
        Lab { root: full_path(root).unwrap_or_else(|_| root.to_path_buf()) }
    }

    /// SRL_LAB_DIR, else the folder the program sits in (target/release under
    /// it as built, the top as shipped), else the current folder (never the
    /// folder it was built in: that path would ship inside the program).
    pub fn from_env() -> Lab {
        let beside_exe = || {
            let exe = std::env::current_exe().ok()?;
            exe.ancestors().skip(1).find(|d| d.join("capture").join("manifest").is_dir()).map(Path::to_path_buf)
        };
        let root = std::env::var_os("SRL_LAB_DIR")
            .map(PathBuf::from)
            .or_else(beside_exe)
            .unwrap_or_else(|| PathBuf::from("."));
        Lab::new(&root)
    }

    /// The folder a game runs from (css/cstrike, tf2/tf); it writes only there.
    pub fn game_dir(&self, game: &Profile) -> PathBuf {
        self.root.join(game.lab_folder).join(game.folder)
    }

    pub fn out_dir(&self) -> PathBuf {
        self.root.join("out")
    }

    /// The lab's `out` and the video's own folder, made before anything is written beside the video.
    pub fn create_output_folders(&self, video: &Path) -> Result<()> {
        let io = |e| RenderError::io(crate::error::Kind::Game, "the output folder", e);
        std::fs::create_dir_all(self.out_dir()).map_err(io)?;
        std::fs::create_dir_all(video.parent().unwrap_or(Path::new("."))).map_err(io)
    }
}

/// The job being rendered: its log lines and the stage last reported.
struct JobLog {
    n: usize,
    lines: Vec<String>,
    stage: &'static str,
    last_pct: i64,
    seconds: f64,
}

pub struct Session<'a> {
    pub lab: Lab,
    sink: Box<dyn FnMut(Event) + 'a>,
    stop: &'a AtomicBool,
    /// Decoded demos per (file, modified, end tick): the runner checks several jobs on one demo.
    pub(crate) players: HashMap<(PathBuf, SystemTime, i64), Rc<Players>>,
    job: Option<JobLog>,
}

impl<'a> Session<'a> {
    pub fn new(lab: Lab, stop: &'a AtomicBool, sink: impl FnMut(Event) + 'a) -> Session<'a> {
        Session { lab, sink: Box::new(sink), stop, players: HashMap::new(), job: None }
    }

    pub fn emit(&mut self, e: Event) {
        (self.sink)(e)
    }

    pub fn line(&mut self, text: impl Into<String>) {
        self.emit(Event::Line(text.into()))
    }

    /// The render's messages: into the job's log, and stage changes as events.
    pub fn say(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        let mut stage = None;
        if let Some(j) = &mut self.job {
            j.lines.push(msg.clone());
            for (key, name) in [
                ("the game answers rcon", "setting up"),
                ("armed", "waiting for the start"),
                ("recording finished", "finishing the file"),
                ("file written", "done"),
            ] {
                if msg.contains(key) && name != j.stage {
                    j.stage = name;
                    stage = Some((j.n, name));
                }
            }
        }
        self.emit(Event::Say(msg));
        if let Some((job, stage)) = stage {
            self.emit(Event::Stage { job, stage });
        }
    }

    /// The recording's progress, 0-1.
    pub fn progress(&mut self, fraction: f64) {
        let Some(j) = &mut self.job else { return };
        let n = j.n;
        let mut events = vec![];
        if j.stage != "recording" {
            j.stage = "recording";
            events.push(Event::Stage { job: n, stage: "recording" });
        }
        events.push(Event::Progress { job: n, fraction });
        let pct = (fraction * 100.0) as i64;
        if pct.div_euclid(10) != j.last_pct.div_euclid(10) {
            j.last_pct = pct;
            events.push(Event::Line(format!("  recording: {pct}% of {:.1} s", j.seconds)));
        }
        for e in events {
            self.emit(e);
        }
    }

    pub(crate) fn start_job(&mut self, n: usize, seconds: f64) {
        self.job = Some(JobLog { n, lines: vec![], stage: "starting the game", last_pct: -1, seconds });
    }

    /// The job's log lines; ends the job.
    pub(crate) fn end_job(&mut self) -> Vec<String> {
        self.job.take().map(|j| j.lines).unwrap_or_default()
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn check_stop(&self) -> Result<()> {
        if self.stopped() {
            Err(RenderError::stopped())
        } else {
            Ok(())
        }
    }

    /// How often waits check on the game: often enough that a wait ends
    /// within a fifth of a second of what it waits for.
    pub const POLL: Duration = Duration::from_millis(200);

    /// Waits, but gives up at once when the user stops the run.
    pub fn sleep(&self, d: Duration) -> Result<()> {
        let end = std::time::Instant::now() + d;
        loop {
            self.check_stop()?;
            let now = std::time::Instant::now();
            if now >= end {
                return Ok(());
            }
            std::thread::sleep((end - now).min(Duration::from_millis(100)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::without_verbatim;

    #[test]
    fn verbatim_prefix_dropped() {
        assert_eq!(without_verbatim(r"\\?\C:\lab\css").as_deref(), Some(r"C:\lab\css"));
        assert_eq!(without_verbatim(r"\\?\UNC\server\share\lab").as_deref(), Some(r"\\server\share\lab"));
        assert_eq!(without_verbatim(r"C:\lab"), None);
        assert_eq!(without_verbatim("/srv/lab"), None);
    }
}
