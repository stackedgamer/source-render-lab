// `srl-render live <jobs.json>`: the live viewfinder from the command line, one command a line on stdin (tests and checks).

use srl_runner::camera::{Camera, Hold, Speed};
use srl_runner::live::{start, Command, Event};
use srl_runner::session::Lab;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;

pub const HELP: &str = "lines: seek <s> [into a freeze s] | own | pose x y z pitch yaw roll fov | shots <camera.json> [speed.json] <s> |
       preview <camera.json> [speed.json] <from> <to> | key player|tripod|still <s> | wear <model|-> [weapon] | note <line>[|<line>...] |
       input <type> <a> <b> (flying, SDL's types: 1025/1026 3 right button, 1024 dx dy, 1027 0 notches, 768/769 scancode 0) |
       wait <s> [all] | quit";

fn read_keys(path: &str) -> Result<serde_json::Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))
}

fn parse(line: &str) -> Result<Option<Command>, String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let num = |i: usize| w.get(i).and_then(|x| x.parse::<f64>().ok()).ok_or(format!("a number in \"{line}\""));
    let keys = |cam: &str, spd: Option<&str>| -> Result<(Camera, Speed), String> {
        let camera = Camera::from_json(&read_keys(cam)?)?;
        let speed = spd.map(|p| read_keys(p).and_then(|v| Speed::from_json(&v))).transpose()?.unwrap_or_default();
        Ok((camera, speed))
    };
    Ok(Some(match w.first().copied() {
        Some("seek") => Command::Seek { at: num(1)?, into: if w.len() > 2 { num(2)? } else { 0.0 } },
        Some("own") => Command::Own,
        Some("pose") => Command::Pose([num(1)?, num(2)?, num(3)?, num(4)?, num(5)?, num(6)?, num(7)?]),
        Some("shots") => {
            let (camera, speed) = keys(w.get(1).ok_or("shots <camera.json>")?, (w.len() > 3).then(|| w[2]))?;
            Command::Shots { camera, speed, at: num(w.len() - 1)?, into: 0.0 }
        }
        Some("preview") => {
            let (camera, speed) = keys(w.get(1).ok_or("preview <camera.json>")?, (w.len() > 4).then(|| w[2]))?;
            let (from, to) = (num(w.len() - 2)?, num(w.len() - 1)?);
            Command::Preview { camera, speed, from, into: 0.0, to, back: from }
        }
        Some("wear") => Command::Wear {
            player_model: w.get(1).filter(|m| **m != "-").unwrap_or(&"").to_string(),
            weapon: w.get(2).unwrap_or(&"").to_string(),
        },
        Some("input") => Command::Input(num(1)? as u32, num(2)? as i32, num(3)? as i32),
        Some("note") => Command::Note(line[4..].trim().split('|').map(str::to_string).collect()),
        Some("key") => {
            let hold = match w.get(1).copied() {
                Some("tripod") => Hold::Tripod,
                Some("still") => Hold::Still,
                _ => Hold::Player,
            };
            Command::MakeKey { hold, at: num(2)?, runner: if w.len() > 3 { num(3)? as usize } else { 0 } }
        }
        _ => return Ok(None),
    }))
}

pub fn live(args: &[String]) -> ExitCode {
    let [file] = args else {
        eprintln!("usage: srl-render live <jobs.json> (its first job), then {HELP}");
        return ExitCode::FAILURE;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let live = start(Lab::from_env(), PathBuf::from(file), None, move |e| {
        let _ = tx.send(e);
    });
    let print = |e: Event| match e {
        Event::View(v) => println!(
            "view at {:.4} fps {:.0} flying {} previewing {} feet {:?} cam {:?}",
            v.at, v.fps, v.flying, v.previewing, v.feet, v.cam
        ),
        Event::Key(k) => println!("key {}", Camera { keys: vec![k] }.to_json()),
        e => println!("{e:?}"),
    };
    // Until it is ready (or gone).
    loop {
        match rx.recv() {
            Ok(Event::Ready { map, length, .. }) => {
                println!("ready: {map}, {length:.2} s");
                break;
            }
            Ok(Event::Ended(why)) => {
                println!("ended: {why:?}");
                return ExitCode::FAILURE;
            }
            Ok(e) => print(e),
            Err(_) => return ExitCode::FAILURE,
        }
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let line = line.trim().to_string();
        if line == "quit" {
            break;
        }
        // `wait s [all]`: the game's events for that long (the views at most twice a second, or all of them).
        if let Some((s, all)) = line.strip_prefix("wait ").and_then(|s| {
            s.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()).map(|n| (n, s.ends_with("all")))
        }) {
            let end = std::time::Instant::now() + std::time::Duration::from_secs_f64(s);
            let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
            while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
                match rx.recv_timeout(left) {
                    Ok(Event::View(v)) if !all && last.elapsed().as_millis() < 500 => {
                        let _ = v;
                    }
                    Ok(e @ Event::View(_)) => {
                        last = std::time::Instant::now();
                        print(e);
                    }
                    Ok(Event::Ended(why)) => {
                        println!("ended: {why:?}");
                        return ExitCode::FAILURE;
                    }
                    Ok(e) => print(e),
                    Err(_) => break,
                }
            }
            continue;
        }
        match parse(&line) {
            Ok(Some(c)) => {
                println!("> {line}");
                live.send(c)
            }
            Ok(None) => eprintln!("? {line}\n{HELP}"),
            Err(e) => eprintln!("{e}"),
        }
    }
    live.close();
    for e in rx.try_iter() {
        if let Event::Ended(why) = e {
            println!("ended: {why:?}");
        }
    }
    ExitCode::SUCCESS
}
