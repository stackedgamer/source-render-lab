// srl-edit: exports an editor project without the app.

use srl_editor::export::{export, Settings};
use srl_editor::media::probe::probe;
use srl_editor::project::{file, TrackKind};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

const USAGE: &str = "\
srl-edit: Source Render Lab's editor command line (docs/editor.md).

  srl-edit export <project.json> <out> [youtube | original | size:<MB>][+10bit]
      exports the project's timeline at 60 fps (default youtube: H.264 .mp4,
      a step below the renders' quality; original: the renders' quality,
      HEVC .mkv; size: H.264 .mp4 under that many MB; +10bit: 10 bits per
      colour, HEVC)
  srl-edit new <project.json> <video>...  a project with the videos end to end
  srl-edit info <project.json>          what's on the timeline
  srl-edit gpu-check <project.json> [every] [dir]
      draws every frame (or every Nth) at full size on the graphics card and
      the processor and compares them: the largest difference, how many
      values differ, and each one's drawing time; the frame differing most
      saved both ways in dir (cpu.ppm, gpu.ppm)";

static STOP: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let load = |k: usize| args.get(k).map(PathBuf::from).ok_or_else(|| USAGE.to_string()).and_then(|p| file::load(&p));
    let result = match args.first().map(String::as_str) {
        Some("export") if args.len() >= 3 => load(1).and_then(|p| {
            let preset = args.get(3).map(|s| Settings::parse(s).ok_or(format!("unknown preset {s}"))).transpose()?;
            let (mut shown, started) = (0, std::time::Instant::now());
            let done =
                export(&p, &preset.unwrap_or(Settings::YOUTUBE), &PathBuf::from(&args[2]), &STOP, &mut |n, total| {
                    let pct = n * 100 / total;
                    if pct != shown {
                        shown = pct;
                        print!("\rexport: {pct} %");
                        let _ = std::io::stdout().flush();
                    }
                })?;
            let secs = started.elapsed().as_secs_f64();
            println!(
                "\nexport: {} ({} frames, {}, {:.1} MB; drawn on the {}; {secs:.1} s, {:.1} frames a second)",
                done.path.display(),
                done.frames,
                done.encoder,
                done.bytes as f64 / 1e6,
                done.drawn_on,
                done.frames as f64 / secs
            );
            Ok(())
        }),
        Some("new") if args.len() >= 3 => (|| {
            let out = PathBuf::from(&args[1]);
            let name = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut p = srl_editor::project::Project::new(&name);
            for v in &args[2..] {
                let m = p.add_media(probe(&PathBuf::from(v))?);
                srl_editor::edit::add(&mut p, m, None);
            }
            file::save(&p, &out).map_err(|e| format!("{}: {e}", out.display()))?;
            println!("{}: {} clips, {}", out.display(), args.len() - 2, p.duration().label());
            Ok(())
        })(),
        Some("info") => load(1).map(|p| {
            println!("{}: {}x{} at {} fps, {}", p.name, p.width, p.height, p.rate.label(), p.duration().label());
            for (k, tr) in p.tracks.iter().enumerate() {
                // Video 1 at the back, Video 2 in front of it, ...; Sound 1 the top sound track.
                let track = match tr.kind {
                    TrackKind::Video => format!("Video {}", k + 1),
                    TrackKind::Audio => format!("Sound {}", k + 1 - p.video_tracks()),
                    TrackKind::Text => "Titles".to_string(),
                };
                for c in &tr.clips {
                    let name = p.media(c.media).map(|m| m.name()).unwrap_or_default();
                    let cross = if c.crossfade > srl_editor::time::Time::ZERO {
                        format!(", crossfade {:.2} s", c.crossfade.secs())
                    } else {
                        String::new()
                    };
                    let keys = if c.placement.key_times().is_empty() { "" } else { ", keys" };
                    let speed = if c.plain() {
                        String::new()
                    } else if c.speed.keys.is_empty() {
                        format!(", speed {} %", c.speed.value)
                    } else {
                        ", speed keys".to_string()
                    };
                    let link = c.link.map(|g| format!(", link {g}")).unwrap_or_default();
                    println!(
                        "  {track} {} – {}  {name} from {}{speed}{cross}{keys}{link}",
                        c.at.label(),
                        c.end().label(),
                        c.from.label()
                    );
                }
            }
        }),
        Some("gpu-check") => load(1).and_then(|p| {
            gpu_check(&p, args.get(2).and_then(|n| n.parse().ok()).unwrap_or(1), args.get(3).map(PathBuf::from))
        }),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The export's frames drawn both ways (`USAGE`), every `every`th.
fn gpu_check(p: &srl_editor::project::Project, every: i64, dir: Option<PathBuf>) -> Result<(), String> {
    use srl_editor::compose::{self, gpu::headless::Headless, Titles};
    use std::time::Instant;
    let mut gpu = Headless::new()?;
    let (w, h) = (p.width, p.height);
    let mut dec = srl_editor::media::decode::Decoders::new(w, h);
    let mut titles = Titles::default();
    let (a, b) = p.span();
    let (first, last) = (p.rate.index(a), p.rate.index(b));
    let (mut most, mut at, mut differ, mut values, mut frames) = (0u8, 0i64, 0u64, 0u64, 0u32);
    let (mut cpu_s, mut gpu_s) = (0.0, 0.0);
    for n in (first..last).step_by(every.max(1) as usize) {
        let t = p.rate.at(n);
        for (m, from) in compose::upcoming(p, t, srl_editor::time::Time::from_secs(0.5)) {
            dec.prepare(m, from);
        }
        let plan = compose::plan::plan(p, t, w, h, &mut dec, &mut titles);
        let started = Instant::now();
        let cpu = compose::draw_plan(&plan);
        cpu_s += started.elapsed().as_secs_f64();
        let started = Instant::now();
        let got = gpu.draw(&plan)?;
        gpu_s += started.elapsed().as_secs_f64();
        let before = most;
        for (x, y) in cpu.rgba.iter().zip(&got) {
            let d = x.abs_diff(*y);
            if d > most {
                (most, at) = (d, n - first);
            }
            differ += (d > 0) as u64;
        }
        if let Some(dir) = dir.as_ref().filter(|_| most > before || frames == 0) {
            for (name, rgba) in [("cpu.ppm", cpu.rgba.as_slice()), ("gpu.ppm", got.as_slice())] {
                let mut f = format!("P6\n{w} {h}\n255\n").into_bytes();
                f.extend(rgba.chunks(4).flat_map(|px| &px[..3]));
                std::fs::write(dir.join(name), f).map_err(|e| e.to_string())?;
            }
        }
        values += got.len() as u64;
        frames += 1;
    }
    let k = 1000.0 / frames.max(1) as f64;
    println!(
        "gpu-check {}: {frames} frames {w}x{h}: largest difference {most} of 255 (frame {at}), {:.4} % of values differ; \
         a frame drawn in {:.1} ms on the processor, {:.1} ms on the {} (upload and readback included)",
        p.name,
        differ as f64 * 100.0 / values.max(1) as f64,
        cpu_s * k,
        gpu_s * k,
        gpu.renderer
    );
    Ok(())
}
