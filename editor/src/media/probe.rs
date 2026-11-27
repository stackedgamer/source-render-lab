// What a media file is: length, frame rate, size, whether it has pictures and sound.

use crate::project::{Media, MediaId};
use crate::time::{Rate, Time};
use std::path::Path;

pub fn probe(path: &Path) -> Result<Media, String> {
    let out = srl_runner::child::command(super::ffprobe())
        .args(["-v", "error", "-show_entries"])
        .arg("stream=codec_type,width,height,r_frame_rate:stream_disposition=attached_pic:format=duration")
        .args(["-of", "compact=nk=0"])
        .arg(path)
        .output()
        .map_err(|e| format!("can't run ffprobe: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |line: &str, k: &str| {
        line.split('|').find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string)).unwrap_or_default()
    };
    let streams: Vec<&str> = text.lines().filter(|l| l.starts_with("stream|")).collect();
    // A music file's cover picture is a "video" stream too: not pictures to show.
    let video =
        streams.iter().find(|l| field(l, "codec_type") == "video" && field(l, "disposition:attached_pic") != "1");
    let audio = streams.iter().any(|l| field(l, "codec_type") == "audio");
    let format = text.lines().find(|l| l.starts_with("format|")).unwrap_or("");
    let bad = |what: &str| format!("{}: {what}", path.display());
    // Its length on its own clock: a sound track's lead-in before 0 isn't part of it.
    let duration = field(format, "duration").parse::<f64>().map_err(|_| bad("no length"))? - super::lead_in(path);
    if duration <= 0.0 || (video.is_none() && !audio) {
        return Err(bad("no pictures or sound in it"));
    }
    let mut m = Media {
        id: MediaId(0),
        // Without Windows' `\\?\` prefix: the path goes to ffmpeg and into the project file.
        path: srl_runner::session::full_path(path).unwrap_or_else(|_| path.to_path_buf()),
        duration: Time::from_secs(duration),
        rate: Rate::new(60, 1),
        width: 0,
        height: 0,
        video: false,
        audio,
        origin: None,
        title: None,
    };
    if let Some(v) = video {
        m.rate = Rate::parse(&field(v, "r_frame_rate")).ok_or(bad("no frame rate"))?;
        m.width = field(v, "width").parse().map_err(|_| bad("no width"))?;
        m.height = field(v, "height").parse().map_err(|_| bad("no height"))?;
        m.video = m.width >= 2 && m.height >= 2;
    }
    Ok(m)
}
