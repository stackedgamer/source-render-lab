// The finished file: the layer's video with the audio, in the container the output's extension names.

use crate::error::{Kind, RenderError, Result};
use crate::game::install::tool;
use crate::session::Session;
use crate::settings::num;
use std::path::Path;

/// The video with the audio, cut to the video's length (a short audio track is
/// padded with silence: a demo's wav came out 1.2 s short once, and cutting the
/// video to it lost frames). For MP4/MOV: the index at the front (plays while
/// downloading), and HEVC tagged hvc1, which Apple's players need. Removes the
/// video-only file after.
pub fn mux(s: &Session, video: &Path, wav: &Path, out: &Path, audio_delay_ms: f64) -> Result<()> {
    let ffmpeg = tool(&s.lab, "ffmpeg");
    let ext = out.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut extra: Vec<&str> = vec![];
    if ext == "mp4" || ext == "mov" {
        extra.extend(["-movflags", "+faststart"]);
        let codec = crate::child::command(tool(&s.lab, "ffprobe"))
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name"])
            .args(["-of", "csv=p=0"])
            .arg(video)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if codec == "hevc" {
            extra.extend(["-tag:v", "hvc1"]);
        }
    }
    let mut cmd = crate::child::command(ffmpeg);
    cmd.args(["-v", "error", "-y", "-i"]).arg(video);
    cmd.arg("-i").arg(wav).args(["-map", "0:v", "-map", "1:a", "-c:v", "copy"]).args(&extra);
    cmd.args(["-af", &format!("adelay={}:all=1,apad", num(audio_delay_ms))]);
    cmd.args(["-c:a", "aac", "-b:a", "192k", "-shortest"]);
    let r = cmd.arg(out).output().map_err(|e| RenderError::io(Kind::Audio, "running ffmpeg", e))?;
    if !r.status.success() {
        let err = String::from_utf8_lossy(&r.stderr);
        let err = err.trim();
        let skip = err.chars().count().saturating_sub(500);
        let tail: String = err.chars().skip(skip).collect();
        return Err(RenderError::new(Kind::Audio, format!("muxing failed: {tail}")));
    }
    let _ = std::fs::remove_file(video);
    Ok(())
}
