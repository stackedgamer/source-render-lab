// The video encoder: which ones ffmpeg has, a one-second test encode, and the arguments the capture layer gets.

use crate::error::{Kind, RenderError, Result};
use crate::game::install::tool;
use crate::session::Session;
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

const COLOR: &str = "-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv";

/// Quality settings per encoder, nearest to docs/capture.md, Encoding (NVENC
/// HEVC p5, tune hq, AQ, lookahead, CQ 16). Only NVENC and the CPU are tested.
pub const ENCODERS: &[(&str, &str)] = &[
    // Constant quality needs -b:v 0 and an explicit -maxrate, or NVENC holds
    // HEVC at about 17 Mbit/s whatever the CQ.
    (
        "hevc_nvenc",
        "-c:v hevc_nvenc -preset p5 -tune hq -rc vbr -cq 16 -b:v 0 -maxrate 200M \
         -spatial-aq 1 -temporal-aq 1 -rc-lookahead 32 -bf 3 -b_ref_mode middle",
    ),
    // No lookahead for H.264: h264_nvenc with -rc-lookahead lost a frame.
    (
        "h264_nvenc",
        "-c:v h264_nvenc -preset p5 -tune hq -rc vbr -cq 16 -b:v 0 -maxrate 200M \
         -spatial-aq 1 -temporal-aq 1 -bf 3 -b_ref_mode middle",
    ),
    // AMD: constant QP, quality preset, pre-analysis. Untested.
    (
        "hevc_amf",
        "-c:v hevc_amf -usage high_quality -quality quality -rc cqp -qp_i 16 -qp_p 17 -preencode 1 -preanalysis 1",
    ),
    (
        "h264_amf",
        "-c:v h264_amf -usage high_quality -quality quality -rc cqp -qp_i 16 -qp_p 17 -qp_b 18 -preanalysis 1",
    ),
    // Intel: intelligent constant quality (ICQ) at 16 with lookahead. Untested.
    ("hevc_qsv", "-c:v hevc_qsv -preset slower -global_quality 16 -look_ahead_depth 32 -extbrc 1"),
    ("h264_qsv", "-c:v h264_qsv -preset slower -global_quality 16 -look_ahead 1"),
    // VAAPI (Linux): constant QP; the frames are uploaded to the GPU first. Untested.
    ("hevc_vaapi", "-vaapi_device /dev/dri/renderD128 -vf hwupload -c:v hevc_vaapi -rc_mode CQP -qp 17"),
    ("h264_vaapi", "-vaapi_device /dev/dri/renderD128 -vf hwupload -c:v h264_vaapi -rc_mode CQP -qp 17"),
    // CPU: CRF a step below SVR's x264 CRF 15, as NVENC CQ 16 is above it.
    // Slow: about 10-30 fps at 1080p, so the game waits for the encoder.
    ("libx265", "-c:v libx265 -preset medium -crf 16 -x265-params log-level=error"),
    ("libx264", "-c:v libx264 -preset medium -crf 14"),
];

const HEVC: &[&str] = &["hevc_nvenc", "hevc_amf", "hevc_qsv", "hevc_vaapi", "libx265"];
const H264: &[&str] = &["h264_nvenc", "h264_amf", "h264_qsv", "h264_vaapi", "libx264"];

pub fn choices() -> Vec<&'static str> {
    ["auto", "hevc", "h264", "avc"].into_iter().chain(ENCODERS.iter().map(|(n, _)| *n)).collect()
}

pub fn is_choice(c: &str) -> bool {
    choices().contains(&c.to_lowercase().as_str())
}

/// Whether a choice can make 10-bit video: the HEVC ones (H.264 at 10 bits
/// is rare in players and NVENC can't make it).
pub fn ten_bit_choice(c: &str) -> bool {
    let c = c.to_lowercase();
    c == "auto" || c == "hevc" || HEVC.contains(&c.as_str())
}

fn args_of(name: &str) -> &'static str {
    ENCODERS.iter().find(|(n, _)| *n == name).map(|(_, a)| *a).unwrap_or("")
}

/// What an encoder adds to take 10-bit frames as 10-bit: the 10-bit format it
/// takes (P010, as the layer sends, else planar 10-bit; VAAPI uploads the
/// P010 frames as they are). None: it can't, and would quietly make 8-bit.
fn ten_bit_args(ffmpeg: &Path, name: &str) -> Option<&'static str> {
    let help = crate::child::command(ffmpeg).args(["-hide_banner", "-h", &format!("encoder={name}")]).output().ok()?;
    let help = String::from_utf8_lossy(&help.stdout);
    let formats = help.lines().find(|l| l.contains("Supported pixel formats"))?;
    let has = |f: &str| formats.split_whitespace().any(|w| w == f);
    if has("p010le") {
        Some("-pix_fmt p010le")
    } else if has("yuv420p10le") {
        Some("-pix_fmt yuv420p10le")
    } else if has("vaapi") {
        Some("")
    } else {
        None
    }
}

/// A one-second 1080p60 test encode as the layer will feed it: NV12, or P010
/// with the 10-bit arguments.
fn works(ffmpeg: &Path, name: &str, ten_bit: Option<&str>) -> bool {
    crate::child::command(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=60"])
        .args(["-t", "1", "-pix_fmt", if ten_bit.is_some() { "p010le" } else { "nv12" }])
        .args(args_of(name).split_whitespace())
        .args(ten_bit.unwrap_or_default().split_whitespace())
        .args(["-f", "null", "-"])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// (encoder name, ffmpeg arguments for the layer). Tested once per choice and
/// bit depth for as long as the program runs (the app renders many times).
static PICKED: Mutex<BTreeMap<(String, u32), (String, String)>> = Mutex::new(BTreeMap::new());

/// The encoder for a choice (auto, hevc, h264 or a name) at 8 or 10 bits.
pub fn pick(s: &mut Session, choice: &str, bit_depth: u32) -> Result<(String, String)> {
    let choice = choice.to_lowercase();
    let ten = bit_depth == 10;
    if ten && !ten_bit_choice(&choice) {
        return Err(RenderError::new(Kind::Encoder, format!("10-bit video needs HEVC, not \"{choice}\"")));
    }
    let key = (choice.clone(), bit_depth);
    if let Some(c) = PICKED.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(c.clone());
    }
    let ffmpeg = tool(&s.lab, "ffmpeg");
    let have = crate::child::command(&ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .map_err(|e| RenderError::new(Kind::Encoder, format!("can't run ffmpeg ({}): {e}", ffmpeg.display())))?;
    // " V....D hevc_nvenc  NVIDIA NVENC hevc encoder"
    let names: Vec<&str> = have
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            match (w.next(), w.next()) {
                (Some(flags), Some(name)) if flags.starts_with('V') => Some(name),
                _ => None,
            }
        })
        .collect();
    let candidates: Vec<&str> = if ENCODERS.iter().any(|(n, _)| *n == choice) {
        vec![ENCODERS.iter().find(|(n, _)| *n == choice).unwrap().0]
    } else if choice == "h264" || choice == "avc" {
        H264.to_vec()
    } else {
        HEVC.to_vec()
    };
    for name in &candidates {
        if !names.contains(name) {
            continue;
        }
        let deep = if ten {
            let Some(a) = ten_bit_args(&ffmpeg, name) else {
                s.say(format!("encoder {name}: ffmpeg's can't make 10-bit"));
                continue;
            };
            Some(a)
        } else {
            None
        };
        if works(&ffmpeg, name, deep) {
            let args: Vec<&str> =
                [args_of(name), deep.unwrap_or_default(), COLOR].into_iter().filter(|a| !a.is_empty()).collect();
            let picked = (name.to_string(), args.join(" "));
            PICKED.lock().unwrap_or_else(|e| e.into_inner()).insert(key, picked.clone());
            return Ok(picked);
        }
        s.say(format!("encoder {name}: ffmpeg has it, but the test encode failed"));
    }
    Err(RenderError::new(Kind::Encoder, format!("no working encoder among {}", candidates.join(", "))))
}

/// The ffmpeg arguments the layer gets. hash (comparing renders): the raw
/// frames for an MD5 per frame instead of encoding; with lossless, also a
/// lossless copy (<output>.ll.mkv). Otherwise the encoder, unless capture_args
/// is set. Returns (arguments, encoder name if one was picked).
pub fn capture_args(s: &mut Session, settings: &Settings, stem: &Path) -> Result<(String, Option<String>)> {
    if settings.hash {
        // H.264 can't hold 10-bit frames on NVENC: HEVC's lossless for those.
        let codec = if settings.bit_depth == 10 { "hevc_nvenc" } else { "h264_nvenc" };
        let args = if settings.lossless {
            // Quoted: the layer keeps a path with spaces whole (config.rs `ffmpeg_args`).
            format!("-c:v {codec} -tune lossless \"{}.ll.mkv\" -f framemd5", stem.display())
        } else {
            "-f framemd5".to_string()
        };
        return Ok((args, None));
    }
    if !settings.capture_args.is_empty() {
        return Ok((settings.capture_args.clone(), None));
    }
    let (name, args) = pick(s, &settings.encoder, settings.bit_depth)?;
    s.say(format!("encoder: {name}"));
    Ok((args, Some(name)))
}
