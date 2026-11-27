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
  srl-edit info <project.json>          what's on the timeline";

static STOP: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let load = |k: usize| args.get(k).map(PathBuf::from).ok_or_else(|| USAGE.to_string()).and_then(|p| file::load(&p));
    let result = match args.first().map(String::as_str) {
        Some("export") if args.len() >= 3 => load(1).and_then(|p| {
            let preset = args.get(3).map(|s| Settings::parse(s).ok_or(format!("unknown preset {s}"))).transpose()?;
            let mut shown = 0;
            let done =
                export(&p, &preset.unwrap_or(Settings::YOUTUBE), &PathBuf::from(&args[2]), &STOP, &mut |n, total| {
                    let pct = n * 100 / total;
                    if pct != shown {
                        shown = pct;
                        print!("\rexport: {pct} %");
                        let _ = std::io::stdout().flush();
                    }
                })?;
            println!(
                "\nexport: {} ({} frames, {}, {:.1} MB)",
                done.path.display(),
                done.frames,
                done.encoder,
                done.bytes as f64 / 1e6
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
