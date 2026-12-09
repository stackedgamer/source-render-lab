// srl-render's tools: what a demo holds, mixing or measuring footsteps, overlay stills, a map's open sky.

use srl_runner::demo::header::{commands, read_header, views};
use srl_runner::overlay::paint::{still, SAMPLE};
use srl_runner::overlay::Overlays;
use srl_runner::replay::steps::{fit, mix, Sounds, GAIN};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

pub(crate) fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::FAILURE
}

pub(crate) fn write(path: &str, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))
}

/// The header and what the demo holds; --views writes the recorded camera,
/// one line per tick: tick, origin x y z, pitch, yaw, roll (each packet starts
/// with the view the client drew that frame).
pub fn demo_info(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else { return fail("usage: srl-render demo-info <demo.dem> [--views out.tsv]") };
    let run = || -> Result<(), String> {
        let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let h = read_header(&b)?;
        let cmds = commands(&b, h.demo_protocol)?;
        let mut counts: BTreeMap<u8, usize> = BTreeMap::new();
        for c in &cmds {
            *counts.entry(c.cmd).or_default() += 1;
        }
        let v = views(&b, &h)?;
        let first_packet = cmds.iter().find(|c| c.cmd == 2).map(|c| c.tick);
        let last = cmds.last().map(|c| c.tick);
        let (m, s) = ((h.seconds / 60.0).floor(), h.seconds % 60.0);
        println!("map {}, player {}, server {}, game {}", h.map, h.client, h.server, h.game);
        println!(
            "{} ticks at {} tick ({}:{s:05.2}), {} frames; demo protocol {}, network protocol {}",
            h.ticks, h.tickrate, m as i64, h.frames, h.demo_protocol, h.network_protocol
        );
        let opt = |t: Option<i32>| t.map(|t| t.to_string()).unwrap_or("?".into());
        println!(
            "packets on ticks {}-{} ({} ticks with a camera); last tick {}",
            opt(first_packet),
            opt(v.keys().next_back().copied()),
            v.len(),
            opt(last)
        );
        let names = [
            "",
            "signon",
            "packet",
            "synctick",
            "consolecmd",
            "usercmd",
            "datatables",
            "stop",
            "stringtables",
            "stringtables",
        ];
        let list: Vec<String> =
            counts.iter().map(|(c, k)| format!("{} {k}", names.get(*c as usize).copied().unwrap_or("?"))).collect();
        println!("commands: {}", list.join(", "));
        if let (Some("--views"), Some(out)) = (args.get(1).map(String::as_str), args.get(2)) {
            let mut text = String::new();
            for (tick, (o, a)) in &v {
                let _ = writeln!(
                    text,
                    "{tick}\t{:.3}\t{:.3}\t{:.3}\t{:.4}\t{:.4}\t{:.4}",
                    o[0], o[1], o[2], a[0], a[1], a[2]
                );
            }
            write(out, &text)?;
            println!("wrote {out}");
        }
        Ok(())
    };
    run().map_or_else(fail, |_| ExitCode::SUCCESS)
}

/// Mixes footsteps into an engine wav, or (--fit) measures the engine's gain and delay.
pub fn mix_steps(args: &[String]) -> ExitCode {
    let usage = "usage: srl-render mix-steps <steps> <engine.wav> <out.wav> <map.bsp> [--gain G] [--offset-ms MS]\n\
                 \x20      srl-render mix-steps --fit <steps> <wav> <map.bsp>";
    let lab = srl_runner::session::Lab::from_env();
    let install = match srl_runner::game::install::find_install(&srl_runner::game::profile::CSS) {
        Ok(i) => i,
        Err(e) => return fail(e),
    };
    let ffmpeg = srl_runner::game::install::tool(&lab, "ffmpeg");
    if args.first().map(String::as_str) == Some("--fit") {
        let [_, steps, wav, bsp] = args else { return fail(usage) };
        let mut sounds = Sounds::new(Path::new(bsp), &lab.game_dir(&srl_runner::game::profile::CSS), &install, ffmpeg);
        let r = fit(Path::new(steps), Path::new(wav), &mut sounds);
        for m in &sounds.missing {
            eprintln!("mix_steps: {m}");
        }
        return match r {
            Ok(report) => {
                print!("{report}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("mix_steps: {e}")),
        };
    }
    if args.len() < 4 {
        return fail(usage);
    }
    let (mut gain, mut offset) = (GAIN, 0.0);
    if let Some(o) = std::env::var("SRL_STEP_OFFSET_MS").ok().and_then(|v| v.parse().ok()) {
        offset = o;
    }
    for pair in args[4..].chunks(2) {
        match (pair[0].as_str(), pair.get(1).and_then(|v| v.parse::<f64>().ok())) {
            ("--gain", Some(g)) => gain = [g as f32; 2],
            ("--offset-ms", Some(o)) => offset = o,
            _ => return fail(usage),
        }
    }
    let mut sounds = Sounds::new(Path::new(&args[3]), &lab.game_dir(&srl_runner::game::profile::CSS), &install, ffmpeg);
    let r = mix(Path::new(&args[0]), Path::new(&args[1]), Path::new(&args[2]), &mut sounds, gain, offset, true);
    for m in &sounds.missing {
        eprintln!("mix_steps: {m}");
    }
    match r {
        Ok(msg) => {
            println!("{msg}");
            ExitCode::SUCCESS
        }
        Err(e) => fail(format!("mix_steps: {e}")),
    }
}

/// srl-render overlay-still <out.png> <width> <height> <overlays JSON>
pub fn overlay_still(args: &[String]) -> ExitCode {
    let [png, w, h, json] = args else {
        eprintln!("usage: srl-render overlay-still <out.png> <width> <height> <overlays JSON>");
        return ExitCode::FAILURE;
    };
    let size = (w.parse::<u32>(), h.parse::<u32>());
    let overlays = serde_json::from_str(json).map_err(|e| e.to_string()).and_then(|v| Overlays::from_json(&v));
    let r = match (size, overlays) {
        ((Ok(w), Ok(h)), Ok(o)) => still(&o, w, h, &SAMPLE, Path::new(png)),
        ((Err(e), _) | (_, Err(e)), _) => Err(e.to_string()),
        (_, Err(e)) => Err(e),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("overlay-still: {e}");
            ExitCode::FAILURE
        }
    }
}

/// srl-render demo-to-replay <demo.dem> [out.replay] [start-tick end-tick] [--player <steam id | bot user id>]
pub fn demo_to_replay(args: &[String]) -> ExitCode {
    let usage =
        "usage: srl-render demo-to-replay <demo.dem> [out.replay] [start-tick end-tick] [--player <steam id | bot user id>]";
    let mut args = args.to_vec();
    let who = match args.iter().position(|a| a == "--player") {
        Some(i) if i + 1 < args.len() => {
            let key = args.remove(i + 1);
            args.remove(i);
            match srl_runner::demo::to_replay::Who::parse(&key) {
                Some(w) => Some(w),
                None => return fail(format!("--player: \"{key}\" isn't a Steam ID or a user id")),
            }
        }
        Some(_) => return fail(usage),
        None => None,
    };
    let Some(demo) = args.first() else { return fail(usage) };
    let rest = &args[1..];
    let (out, ticks) = match rest.first() {
        Some(o) if o.parse::<i32>().is_err() => (Some(Path::new(o)), &rest[1..]),
        _ => (None, rest),
    };
    let range = match ticks {
        [] => None,
        [a, b] => match (a.parse::<i32>(), b.parse::<i32>()) {
            (Ok(a), Ok(b)) if a < b => Some((a, b)),
            _ => return fail(usage),
        },
        _ => return fail(usage),
    };
    let elsewhere = srl_runner::session::Lab::from_env().root.join("data").join("demos");
    let path = out.map_or_else(
        || srl_runner::demo::to_replay::replay_path(Path::new(demo), range, &elsewhere),
        Path::to_path_buf,
    );
    match srl_runner::demo::to_replay::convert_file(Path::new(demo), &path, range, who) {
        Ok(s) => {
            println!(
                "wrote {}: {} ticks at {} tick, replay tick 0 = demo tick {}",
                path.display(),
                s.frames,
                s.tickrate,
                s.first_tick
            );
            for f in &s.followed {
                let who = if f.own { "the recorder playing" } else { "followed" };
                println!("  ticks {}-{}: {} ({who})", f.start, f.end, f.name);
            }
            println!(
                "  {} ticks filled between updates (longest gap {}), {} cuts (teleports, other players, long gaps), \
                 {} landings put back in gaps, {} stretches with jumps from the server's footsteps",
                s.filled, s.longest_gap, s.cuts, s.landings, s.heard
            );
            ExitCode::SUCCESS
        }
        Err(e) => fail(format!("demo-to-replay: {e}")),
    }
}

/// srl-render upgrade-replay <old.replay> <map> [out.replay]
pub fn upgrade_replay(args: &[String]) -> ExitCode {
    let (old, map, out) = match args {
        [old, map] => (Path::new(old), map, None),
        [old, map, out] => (Path::new(old), map, Some(Path::new(out))),
        _ => return fail("usage: srl-render upgrade-replay <old.replay> <map> [out.replay]"),
    };
    let elsewhere = srl_runner::session::Lab::from_env().root.join("data").join("replays");
    let out = out.map_or_else(|| srl_runner::replay::upgrade::copy_path(old, map, &elsewhere), Path::to_path_buf);
    match srl_runner::replay::upgrade::save_copy(old, map, &out) {
        Ok(what) => {
            println!("wrote {} from {what}", out.display());
            ExitCode::SUCCESS
        }
        Err(e) => fail(format!("upgrade-replay: {e}")),
    }
}

/// srl-render open-sky <map> [picture.png]: the map's open-sky file made (or found in the cache), and as a picture
/// (north up, lighter = higher shelter, black = open sky, green = a tree's crown).
pub fn open_sky(args: &[String]) -> ExitCode {
    let (Some(map), picture) = (args.first(), args.get(1)) else {
        return fail("usage: srl-render open-sky <map> [picture.png]");
    };
    let lab = srl_runner::session::Lab::from_env();
    let (path, line) = match srl_runner::weather::open_sky::for_map(&lab, &srl_runner::game::profile::CSS, map) {
        Ok(r) => r,
        Err(e) => return fail(format!("open-sky: {e}")),
    };
    println!("{line}\n{}", path.display());
    let Some(picture) = picture else { return ExitCode::SUCCESS };
    let Some(sky) = srl_runner::weather::open_sky::OpenSky::read(&path) else {
        return fail(format!("open-sky: {} can't be read back", path.display()));
    };
    let covered: Vec<i16> = sky.heights.iter().copied().filter(|v| *v != srl_runner::weather::open_sky::OPEN).collect();
    let (lo, hi) =
        (covered.iter().min().copied().unwrap_or(0) as f32, covered.iter().max().copied().unwrap_or(1) as f32);
    let Some(mut pix) = tiny_skia::Pixmap::new(sky.w.max(1), sky.h.max(1)) else { return fail("open-sky: no picture") };
    for (i, px) in pix.pixels_mut().iter_mut().enumerate() {
        // Rows of the file go up in y; the picture's go down, so north stays up.
        let (x, y) = (i as u32 % sky.w, sky.h - 1 - i as u32 / sky.w);
        let v = sky.heights[(y * sky.w + x) as usize];
        let g = if v == srl_runner::weather::open_sky::OPEN {
            0
        } else {
            (40.0 + 215.0 * (v as f32 - lo) / (hi - lo).max(1.0)) as u8
        };
        let bw = srl_runner::weather::open_sky::band_size(sky.w, sky.h).0;
        let crown = sky.leaves[(y / 2 * bw + x / 2) as usize][0] != srl_runner::weather::open_sky::OPEN;
        let (r, b) = if crown { (g / 3, g / 3) } else { (g, g) };
        *px = tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, 255).unwrap();
    }
    match pix.save_png(picture) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(format!("open-sky: {picture}: {e}")),
    }
}
