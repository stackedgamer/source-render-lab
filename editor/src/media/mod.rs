// Media files through the ffmpeg program: what a file is (probe), its pictures
// (decode), its sound, and the small copy used for scrubbing. In-process
// decoding (libav) can replace these later without touching the rest.

pub mod decode;
pub mod probe;
pub mod scrub;
pub mod sound;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn tool(name: &str, var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| srl_runner::game::install::tool(&srl_runner::session::Lab::from_env(), name))
}

/// ffmpeg: SRL_FFMPEG, else the one the renders use (win-tools on Windows, else PATH).
pub fn ffmpeg() -> PathBuf {
    tool("ffmpeg", "SRL_FFMPEG")
}

pub fn ffprobe() -> PathBuf {
    tool("ffprobe", "SRL_FFPROBE")
}

/// ffmpeg's input -ss value for time `t` of a file, on the file's own clock
/// (where its first picture is 0). An AAC sound track starts before that (in
/// the renders' .mkv 23 ms, the encoder's lead-in), and ffmpeg counts -ss from
/// the earliest stream: without this, sound came 23 ms late and a picture
/// seeked to came a frame early.
pub(crate) fn seek_arg(path: &Path, t: crate::time::Time) -> String {
    format!("{:.6}", (t.secs() + lead_in(path)).max(0.0))
}

/// How far before 0 a file's earliest stream starts (seconds; asked once per file).
pub(crate) fn lead_in(path: &Path) -> f64 {
    static KNOWN: Mutex<Option<HashMap<PathBuf, f64>>> = Mutex::new(None);
    if let Some(&s) = KNOWN.lock().unwrap().get_or_insert_default().get(path) {
        return s;
    }
    let out = srl_runner::child::command(ffprobe())
        .args(["-v", "error", "-show_entries", "format=start_time", "-of", "default=nw=1:nk=1"])
        .arg(path)
        .output();
    let start: f64 = out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(0.0);
    let lead = (-start).max(0.0);
    KNOWN.lock().unwrap().get_or_insert_default().insert(path.to_path_buf(), lead);
    lead
}
