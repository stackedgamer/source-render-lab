// Export: every frame from the compositor at full size and the mixed sound, into
// ffmpeg with the renders' own encoder choice and quality (game/encoder.rs),
// as the settings ask (settings.rs). Frames drawn on the graphics card where
// there is one (draw.rs). A 10-bit export is drawn in 16-bit values from the
// decoders on, on the processor, so nothing on the way has 8-bit steps.

mod draw;
mod settings;
pub use settings::{Codec, Quality, Settings};

use crate::compose;
use crate::compose::sample::Sample;
use crate::media::{decode::Decoders, ffmpeg, sound::Sounds};
use crate::mix::{self, RATE};
use crate::project::Project;
use crate::time::{Rate, Time};
use srl_runner::game::encoder;
use srl_runner::session::{Lab, Session};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

const COLOR: &str = "-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv";
/// Sound is mixed and written this much at a time.
const SOUND_CHUNK: f64 = 30.0;

pub struct Exported {
    pub path: PathBuf,
    pub frames: u64,
    pub encoder: String,
    pub bytes: u64,
    /// What drew the frames: the graphics card (its name) or the processor.
    pub drawn_on: String,
}

/// The encoder's name, arguments and sound bitrate for the settings and a length.
/// `scale` lowers the size limit's bitrate for another try.
fn encoder_args(
    set: &Settings,
    seconds: f64,
    scale: f64,
    stop: &AtomicBool,
) -> Result<(String, String, String), String> {
    let mut s = Session::new(Lab::from_env(), stop, |_| {});
    let (name, args) = encoder::pick(&mut s, set.family(), set.bit_depth()).map_err(|e| e.to_string())?;
    let audio = format!("{}k", set.audio_kbit);
    let mb = match set.quality {
        Quality::Steps(n) => return Ok((name, settings::coarser(&args, n), audio)),
        Quality::Size(mb) => mb,
    };
    // A few percent under the size, for the container and the encoder's swing.
    let kbit = (mb * 8000.0 * 0.94 * scale / seconds - set.audio_kbit as f64).floor();
    if kbit < 150.0 {
        return Err(format!("{seconds:.0} s doesn't fit in {mb} MB at a watchable quality"));
    }
    let up_to_codec = args.find(&name).map(|k| &args[..k + name.len()]).unwrap_or("");
    // The 10-bit format the encoder takes, as pick chose it.
    let deep = args.split_whitespace().skip_while(|a| *a != "-pix_fmt").take(2).collect::<Vec<_>>().join(" ");
    let tune = match name.as_str() {
        "h264_nvenc" | "hevc_nvenc" => "-preset p5 -tune hq -rc vbr -spatial-aq 1",
        "libx264" | "libx265" => "-preset medium",
        _ => "",
    };
    let rate = format!("-b:v {kbit}k -maxrate {}k -bufsize {}k", kbit * 1.5, kbit * 2.0);
    Ok((name.clone(), format!("{up_to_codec} {tune} {rate} {deep} {COLOR}"), audio))
}

/// The video filter: RGBA to the encoder's YUV in BT.709 (scaled down to
/// `height` if asked; P010 at 10 bits), plus the encoder's own filter if it
/// has one (VAAPI uploads to the graphics card).
fn split_filter(args: &str, height: Option<u32>, ten_bit: bool) -> (String, Vec<String>) {
    let size = height.map(|h| format!("-2:{h}:flags=lanczos:")).unwrap_or_default();
    let format = if ten_bit { "p010le" } else { "nv12" };
    let mut vf = format!("scale={size}out_color_matrix=bt709:out_range=tv,format={format}");
    let mut rest = vec![];
    let mut it = args.split_whitespace();
    while let Some(a) = it.next() {
        if a == "-vf" {
            vf = format!("{vf},{}", it.next().unwrap_or("null"));
        } else {
            rest.push(a.to_string());
        }
    }
    (vf, rest)
}

/// Writes the sound of the part exported (`Project::span`) as raw 48 kHz stereo floats. False if no clip has sound.
fn write_sound(p: &Project, path: &Path, stop: &AtomicBool) -> Result<bool, String> {
    let sound = p.tracks_of(crate::project::TrackKind::Audio);
    let has = sound.flat_map(|t| &p.tracks[t].clips).any(|c| p.media(c.media).is_some_and(|m| m.audio));
    if !has {
        return Ok(false);
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| e.to_string())?);
    let ((mut a, end), step) = (p.span(), Time::from_secs(SOUND_CHUNK));
    let (mut sounds, mut mixer) = (Sounds::default(), mix::Mixer::default());
    while a < end && !stop.load(Ordering::Relaxed) {
        let b = (a + step).min(end);
        for s in mixer.mix(p, a, b, &mut |m, t, n| sounds.read(m, t, n)) {
            f.write_all(&s.to_le_bytes()).map_err(|e| e.to_string())?;
        }
        a = b;
    }
    f.flush().map_err(|e| e.to_string())?;
    Ok(true)
}

/// Exports the timeline (its range, if one is marked) to `out`. `progress(done, total)` after every frame.
pub fn export(
    p: &Project,
    set: &Settings,
    out: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Exported, String> {
    let total = frames(p, set).1;
    if total == 0 {
        return Err("the timeline is empty".into());
    }
    let sound_path = out.with_extension("sound.f32");
    let result = (|| {
        let sound = write_sound(p, &sound_path, stop)?.then_some(sound_path.as_path());
        // The size limit is a promise: an encoder that went over gets another
        // go at a bitrate lowered by as much as it went over.
        let mut scale = 1.0;
        for _ in 0..3 {
            let (name, args, audio_rate) = encoder_args(set, (p.span().1 - p.span().0).secs(), scale, stop)?;
            let drawn_on = encode(p, set, &args, &audio_rate, sound, out, stop, progress)?;
            let bytes = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
            match set.quality {
                Quality::Size(mb) if bytes as f64 > mb * 1e6 => scale *= mb * 1e6 / bytes as f64 * 0.97,
                _ => return Ok(Exported { path: out.to_path_buf(), frames: total, encoder: name, bytes, drawn_on }),
            }
        }
        Err("the encoder couldn't keep it under the size".to_string())
    })();
    let _ = std::fs::remove_file(&sound_path);
    result.inspect_err(|_| {
        let _ = std::fs::remove_file(out);
    })
}

/// The export's frame rate: the settings', else the project's.
fn rate(p: &Project, set: &Settings) -> Rate {
    set.fps.map(|f| Rate::new(f, 1)).unwrap_or(p.rate)
}

/// The first frame exported (at the export's rate) and how many: the range's, or the whole timeline's.
fn frames(p: &Project, set: &Settings) -> (i64, u64) {
    let (a, b) = p.span();
    let r = rate(p, set);
    let first = r.index(a);
    (first, (r.index(b) - first).max(0) as u64)
}

/// One encode of every frame (and the sound) into `out`: in 16-bit values at
/// 10 bits on the processor, else 8-bit on the graphics card if there is one.
/// What drew the frames.
#[allow(clippy::too_many_arguments)]
fn encode(
    p: &Project,
    set: &Settings,
    args: &str,
    audio_rate: &str,
    sound: Option<&Path>,
    out: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    if set.ten_bit {
        let mut on_cpu = |plan: &compose::Plan<u16>| compose::draw_plan(plan).rgba;
        encode_in::<u16>(p, set, args, audio_rate, sound, out, stop, progress, &mut on_cpu)?;
        return Ok("processor".into());
    }
    let mut drawing = draw::Drawing::new();
    encode_in::<u8>(p, set, args, audio_rate, sound, out, stop, progress, &mut |plan| drawing.draw(plan))?;
    Ok(drawing.on)
}

#[allow(clippy::too_many_arguments)]
fn encode_in<S: Sample>(
    p: &Project,
    set: &Settings,
    args: &str,
    audio_rate: &str,
    sound: Option<&Path>,
    out: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
    draw: &mut dyn FnMut(&compose::Plan<S>) -> std::sync::Arc<Vec<S>>,
) -> Result<(), String> {
    let (first, total) = frames(p, set);
    let rate = rate(p, set);
    let (vf, enc) = split_filter(args, set.scale_to(p.height), set.ten_bit);
    let mut cmd = srl_runner::child::command(ffmpeg());
    cmd.args(["-y", "-v", "error", "-nostdin", "-f", "rawvideo", "-pix_fmt", S::RGBA]).args([
        "-s",
        &format!("{}x{}", p.width, p.height),
        "-framerate",
        &rate.label(),
        "-i",
        "-",
    ]);
    if let Some(sound) = sound {
        cmd.args(["-f", "f32le", "-ar", &RATE.to_string(), "-ac", "2", "-i"]).arg(sound);
        cmd.args(["-map", "0:v", "-map", "1:a", "-c:a", "aac", "-b:a", audio_rate]);
    }
    cmd.args(["-vf", &vf]).args(&enc);
    if set.mp4 {
        cmd.args(["-movflags", "+faststart"]);
    }
    let mut child = cmd
        .arg(out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run ffmpeg: {e}"))?;
    let mut stderr = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut s);
        s
    });
    // Frames go to ffmpeg from a thread of their own, so the next one is
    // drawn while one is written (one frame waits at most).
    let mut stdin = child.stdin.take().expect("piped");
    let (to_ffmpeg, frames_in) = std::sync::mpsc::sync_channel::<std::sync::Arc<Vec<S>>>(1);
    let writer = std::thread::spawn(move || {
        let mut written = 0;
        for f in frames_in {
            if stdin.write_all(&S::bytes(&f)).is_err() {
                break;
            }
            written += 1;
        }
        written
    });
    let mut dec = Decoders::<S>::new(p.width, p.height);
    let mut titles = compose::Titles::<S>::default();
    let ahead = Time::from_secs(0.5);
    for n in 0..total {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let t = rate.at(first + n as i64);
        for (m, from) in compose::upcoming(p, t, ahead) {
            dec.prepare(m, from);
        }
        let rgba = draw(&compose::plan::plan(p, t, p.width, p.height, &mut dec, &mut titles));
        if to_ffmpeg.send(rgba).is_err() {
            break;
        }
        progress(n + 1, total);
    }
    drop(to_ffmpeg);
    let written = writer.join().unwrap_or(0);
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if stop.load(Ordering::Relaxed) {
        return Err("stopped".to_string());
    }
    if !status.success() || written < total {
        return Err(format!("ffmpeg failed: {}", errors.trim()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        let (vf, rest) = split_filter("-vaapi_device /dev/dri/renderD128 -vf hwupload -c:v h264_vaapi", None, false);
        assert!(vf.ends_with("format=nv12,hwupload"));
        assert!(split_filter("-c:v hevc_nvenc", None, true).0.ends_with("format=p010le"));
        let (vf, _) = split_filter("-c:v libx264", Some(720), false);
        assert!(vf.starts_with("scale=-2:720:flags=lanczos:out_color_matrix=bt709"));
        assert_eq!(rest, ["-vaapi_device", "/dev/dri/renderD128", "-c:v", "h264_vaapi"]);
    }
}
