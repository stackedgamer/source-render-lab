// The layer's settings from the environment (SRL_CAPTURE_*), and the -insecure check nothing works without.

use std::sync::{LazyLock, atomic::AtomicBool};
pub(crate) struct Config {
    pub out: Option<String>,
    pub fps: String,
    pub ffmpeg: String,
    pub args: Vec<String>,
    /// Start recording at the first present after this file exists (the
    /// engine's `startmovie <name> wav` creates it). Unset: start at once.
    pub start_file: Option<std::path::PathBuf>,
    /// Stop after this many video frames. Unset: record until the game exits.
    pub frames: Option<u64>,
    /// Game frames per video frame; above 1, they're blended (motion blur).
    pub blur_mult: u64,
    /// How many of those frames, from the first, go into each video frame.
    pub blur_frames: u64,
    /// Motion blur: cover the frames outside the exposure with one long game
    /// frame instead of drawing them (needs the game-time clock and the
    /// srl_tickrate plugin). `SRL_CAPTURE_BLUR_SKIP=0` turns it off.
    pub blur_skip: bool,
    /// 10-bit frames (P010) instead of 8-bit NV12: `SRL_CAPTURE_BITS=10`.
    pub deep: bool,
    /// The shutter's shape: the share of the exposure over which the blended
    /// frames' weights fade in and out (0 all equal, 1 a bell),
    /// `SRL_CAPTURE_SHUTTER_FADE`.
    pub shutter_fade: f64,
    /// The live viewfinder (`SRL_CAPTURE_VIEWFINDER=1`, no recording): the look
    /// effects drawn into the game window's own picture.
    pub viewfinder: bool,
}

impl Config {
    /// Whether the layer does anything: a recording, or the viewfinder.
    pub(crate) fn active(&self) -> bool {
        self.out.is_some() || self.viewfinder
    }
}

/// Set when a recording starts. Each process records once, even if the game
/// recreates its device or swapchain.
pub(crate) static STARTED: AtomicBool = AtomicBool::new(false);

pub(crate) static CONFIG: LazyLock<Config> = LazyLock::new(|| {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let args = ffmpeg_args(&var("SRL_CAPTURE_ARGS").unwrap_or_else(|| {
        // Constant quality needs -b:v 0 and an explicit -maxrate, or NVENC
        // holds HEVC at about 17 Mbit/s whatever the CQ.
        concat!(
            "-c:v hevc_nvenc -preset p5 -tune hq -rc vbr -cq 16 -b:v 0 -maxrate 200M ",
            "-spatial-aq 1 -temporal-aq 1 -rc-lookahead 32 -bf 3 -b_ref_mode middle ",
            "-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        )
        .into()
    }));
    let mut out = var("SRL_CAPTURE_OUT");
    // Hard rule: never touch a process that wasn't started with -insecure, so a
    // VAC-secured game never has this layer doing anything inside it.
    if out.is_some() && !started_insecure() {
        log!("refusing to record: the process wasn't started with -insecure");
        out = None;
    }
    let viewfinder = out.is_none() && var("SRL_CAPTURE_VIEWFINDER").is_some_and(|v| v == "1") && started_insecure();
    if viewfinder {
        log!("the live viewfinder: the look effects in the window, nothing recorded");
    }
    let blur_mult = var("SRL_CAPTURE_BLUR_MULT").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 1000);
    let exposure: f64 = var("SRL_CAPTURE_BLUR_EXPOSURE").and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let blur_frames = ((blur_mult as f64 * exposure).round() as u64).clamp(1, blur_mult);
    let blur_skip = var("SRL_CAPTURE_BLUR_SKIP").is_none_or(|v| v != "0");
    Config {
        blur_mult,
        blur_skip,
        blur_frames,
        deep: var("SRL_CAPTURE_BITS").is_some_and(|v| v == "10"),
        shutter_fade: var("SRL_CAPTURE_SHUTTER_FADE").and_then(|v| v.parse().ok()).unwrap_or(0.0f64).clamp(0.0, 1.0),
        out,
        viewfinder,
        fps: var("SRL_CAPTURE_FPS").unwrap_or_else(|| "60".into()),
        ffmpeg: var("SRL_CAPTURE_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
        args,
        start_file: var("SRL_CAPTURE_START_FILE").map(Into::into),
        frames: var("SRL_CAPTURE_FRAMES").and_then(|v| v.parse().ok()),
    }
});

/// Whether `path` exists, ignoring the case of its file name: the engine
/// writes `name.WAV` in some folders and `name.wav` in others.
pub(crate) fn file_exists_any_case(path: &std::path::Path) -> bool {
    if path.exists() {
        return true;
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return false };
    let name = name.to_string_lossy();
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&name)))
        .unwrap_or(false)
}

/// Whether the process's own command line contains `-insecure`.
pub(crate) fn started_insecure() -> bool {
    #[cfg(target_os = "linux")]
    let args: Vec<String> = std::fs::read("/proc/self/cmdline")
        .map(|b| b.split(|&c| c == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect())
        .unwrap_or_default();
    // On Windows, std parses the process's own GetCommandLineW() each time, so
    // this is the real command line the game was started with.
    #[cfg(not(target_os = "linux"))]
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    args.iter().skip(1).any(|a| a.eq_ignore_ascii_case("-insecure"))
}

/// ffmpeg's options from one line: split at spaces except inside double
/// quotes, so a path with a space (`"C:\Users\Jane Doe\a.ll.mkv"`) stays one.
fn ffmpeg_args(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        if c == '"' {
            (quoted, any) = (!quoted, true);
        } else if c.is_whitespace() && !quoted {
            if any {
                out.push(std::mem::take(&mut word));
            }
            any = false;
        } else {
            word.push(c);
            any = true;
        }
    }
    if any {
        out.push(word);
    }
    out
}

#[cfg(test)]
mod ffmpeg_args_tests {
    #[test]
    fn quotes_keep_a_path_with_spaces_whole() {
        let a = super::ffmpeg_args(r#"-c:v h264_nvenc  "/mnt/My Videos/a.ll.mkv" -f framemd5"#);
        assert_eq!(a, ["-c:v", "h264_nvenc", "/mnt/My Videos/a.ll.mkv", "-f", "framemd5"]);
        assert_eq!(super::ffmpeg_args(r#"-metadata title="" "#), ["-metadata", "title="]);
    }
}
