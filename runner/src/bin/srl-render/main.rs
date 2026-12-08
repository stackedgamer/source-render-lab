// srl-render: the runner's command line (job files, one render, the game, rcon, and the demo and footstep tools).

#[cfg(unix)]
mod live;
mod players;
mod tools;

use srl_runner::events::Event;
use srl_runner::game::profile::{Profile, ALL};
use srl_runner::session::{Lab, Session};
use srl_runner::settings::{all_settings, Settings};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

const USAGE: &str = "\
srl-render: renders SourceJump and Momentum replays and Source game demos (CS:S, TF2, DoD:S, HL2DM, Momentum) with the game (docs/runner.md).

  srl-render jobs <jobs.json> [--check] [--json] [--only 1,3]
      every job checked first, then rendered one game launch each;
      --json prints progress as JSON lines (the app's events)
  srl-render render <file.replay|file.dem> <out.mkv> [seconds | start-tick end-tick]
      one render, settings from SRL_* variables (docs/runner.md)
  srl-render run-css [game args...]     just start the game (-insecure always)
  srl-render run-tf2|run-dods|run-hl2dm [game args...]   the same for TF2, DoD:S, HL2DM
  srl-render pick-encoder               the encoder a render would use
  srl-render rcon \"command; another\" ...
  srl-render live <jobs.json>           the live camera viewfinder on its first job,
      driven by lines on stdin (seek, own, pose, shots, preview, key, wait, quit)
  srl-render demo-info <demo.dem> [--views out.tsv]
  srl-render demo-players <demo.dem> [--out prefix] [--max-tick N] [--every N] [--views entity file]
  srl-render demo-to-replay <demo.dem> [out.replay] [start-tick end-tick] [--player <steam id | bot user id>]
      a CS:S player's demo as a shavit replay beside it (<demo>.dem.replay)
  srl-render upgrade-replay <old.replay | ksf.rec> <map> [out.replay]
      a replay that doesn't name its map (shavit before format 3, btimes, KSF's .rec) as format 12 beside it (<name>.<map>.replay)
  srl-render mix-steps <steps> <engine.wav> <out.wav> <map.bsp> [--gain G] [--offset-ms MS]
  srl-render mix-steps --fit <steps> <wav with the steps played in the game> <map.bsp>
  srl-render overlay-still <out.png> <width> <height> <overlays JSON>
      the overlays at the app preview's sample moment (transparent PNG)
  srl-render open-sky <map> [picture.png]
      where the sky is open over a CS:S map (docs/weather.md), made or from the cache; as a picture

Steam must be running. One game at a time. Ctrl+C closes the game first.";

static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_interrupt(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// Ctrl+C and Ctrl+Break in the console: handled, so the runner lives on to
/// close the game (the game's own process group doesn't get them).
#[cfg(windows)]
unsafe extern "system" fn on_console_event(event: u32) -> i32 {
    const CTRL_C_EVENT: u32 = 0;
    const CTRL_BREAK_EVENT: u32 = 1;
    if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
        STOP.store(true, Ordering::Relaxed);
        return 1;
    }
    0
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

fn catch_ctrl_c() {
    #[cfg(unix)]
    // SAFETY: the handler only stores to an atomic, which is signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, on_interrupt as *const () as libc::sighandler_t);
    }
    #[cfg(windows)]
    // SAFETY: the handler only stores to an atomic; Windows runs it on its own thread.
    unsafe {
        SetConsoleCtrlHandler(Some(on_console_event), 1);
    }
}

/// A session printing for people: lines on stdout (stderr with --json, where
/// stdout carries the JSON events).
fn session(json: bool) -> Session<'static> {
    Session::new(Lab::from_env(), &STOP, move |e: Event| match (&e, json) {
        (Event::Line(l), false) => println!("{l}"),
        (Event::Say(m), false) => println!("render: {m}"),
        (Event::Line(l), true) => eprintln!("{l}"),
        (Event::Say(m), true) => eprintln!("render: {m}"),
        (_, true) => {
            if let Some(v) = e.to_json() {
                println!("{v}");
            }
        }
        _ => {}
    })
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else { return fail(USAGE) };
    let rest = &args[1..];
    catch_ctrl_c();
    match cmd.as_str() {
        "jobs" => jobs(rest),
        "render" => render(rest),
        c if game_to_run(c).is_some() => run_game(game_to_run(c).unwrap(), rest),
        "pick-encoder" => {
            let mut s = session(false);
            let choice = std::env::var("SRL_ENCODER").unwrap_or_else(|_| "auto".into());
            let bits = if std::env::var("SRL_BIT_DEPTH").is_ok_and(|b| b == "10") { 10 } else { 8 };
            match srl_runner::game::encoder::pick(&mut s, &choice, bits) {
                Ok((name, args)) => {
                    println!("{name}\n{args}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("render: {e}")),
            }
        }
        "rcon" => {
            let cmds: Vec<&str> = rest.iter().map(String::as_str).collect();
            match srl_runner::game::rcon::rcon(&cmds, std::time::Duration::from_secs(90), &|| {
                STOP.load(Ordering::Relaxed)
            }) {
                Ok(out) => {
                    print!("{out}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        #[cfg(unix)]
        "live" => live::live(rest),
        "demo-info" => tools::demo_info(rest),
        "demo-players" => players::demo_players(rest),
        "demo-to-replay" => tools::demo_to_replay(rest),
        "upgrade-replay" => tools::upgrade_replay(rest),
        "mix-steps" => tools::mix_steps(rest),
        "overlay-still" => tools::overlay_still(rest),
        "open-sky" => tools::open_sky(rest),
        "-h" | "--help" | "help" => {
            println!("{USAGE}\n\nSettings (in a job file's \"defaults\" or a job):");
            for (name, help) in all_settings() {
                println!("  {name:<18} {help}");
            }
            ExitCode::SUCCESS
        }
        _ => fail(USAGE),
    }
}

fn jobs(args: &[String]) -> ExitCode {
    let mut opts = srl_runner::jobs::Options::default();
    let mut json = false;
    let mut files = vec![];
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--check" => opts.check_only = true,
            "--only" => {
                let list = args.get(i + 1).map(|l| l.split(',').map(|x| x.trim().parse::<usize>()).collect());
                match list {
                    Some(Ok(set)) => opts.only = Some(set),
                    _ => return fail("jobs: --only takes job numbers, e.g. --only 1,3"),
                }
                i += 1;
            }
            a if a.starts_with("--") => return fail(format!("jobs: unknown option {a}\n\n{USAGE}")),
            a => files.push(PathBuf::from(a)),
        }
        i += 1;
    }
    let [file] = files.as_slice() else { return fail(USAGE) };
    let mut s = session(json);
    match srl_runner::jobs::run(&mut s, file, &opts) {
        Ok(o) if o.stopped => ExitCode::from(130),
        Ok(o) if o.all_ok => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => fail(format!("jobs: {e}")),
    }
}

/// One render with settings from SRL_* variables, through the same check and
/// render as a job (written as a one-job file next to the output).
fn render(args: &[String]) -> ExitCode {
    let (input, out, range) = match args {
        [i, o, r @ ..] if r.len() <= 2 => (Path::new(i), Path::new(o), r),
        _ => return fail(USAGE),
    };
    let settings = match Settings::from_env() {
        Ok(s) => s,
        Err(e) => return fail(format!("render: {e}")),
    };
    let nums: Result<Vec<f64>, _> = range.iter().map(|x| x.parse::<f64>()).collect();
    let Ok(nums) = nums else { return fail(USAGE) };
    let mut s = session(false);
    let kind = match srl_runner::replay::file::input_kind(input) {
        Ok(k) => k,
        Err(e) => return fail(format!("render: {e}")),
    };
    let (start, end) = match (kind, nums.as_slice()) {
        (srl_runner::events::InputKind::Demo, [a, b]) => (Some(*a), Some(*b)),
        (srl_runner::events::InputKind::Demo, []) => (None, None),
        (srl_runner::events::InputKind::Replay, n) if n.len() <= 1 => {
            // SRL_REPLAY_FRAME: the recorded tick to start on.
            let frame: f64 = std::env::var("SRL_REPLAY_FRAME").ok().and_then(|f| f.parse().ok()).unwrap_or(0.0);
            let start = if frame > 0.0 {
                let rate = if srl_runner::replay::file::is_momentum(input) {
                    srl_runner::momentum::file::read(input).map(|h| h.tickrate as f64)
                } else {
                    srl_runner::replay::file::read_replay(input).map(|h| h.tickrate as f64)
                };
                match rate {
                    Ok(r) => Some(frame / r),
                    Err(e) => return fail(format!("render: {e}")),
                }
            } else {
                None
            };
            (start, n.first().map(|secs| start.unwrap_or(0.0) + secs))
        }
        _ => return fail(USAGE),
    };
    let job = srl_runner::jobs::file::Job {
        n: 1,
        name: String::new(),
        input: Some(std::path::absolute(input).unwrap_or(input.into())),
        race: Vec::new(),
        output: Some(std::path::absolute(out).unwrap_or(out.into())),
        start,
        end,
        player: None,
        settings: Ok(settings.clone()),
    };
    let plan = match srl_runner::jobs::run::check_job(&mut s, &job, &settings) {
        Ok(p) => p,
        Err(e) => return fail(format!("render: {e}")),
    };
    let output = job.output.clone().unwrap();
    let (rendered, log) = srl_runner::jobs::run::render_logged(&mut s, 1, &plan, &settings, &output);
    if let Some(log) = log {
        s.line(format!("log: {}", log.display()));
    }
    match rendered {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => fail(format!("render: {e}")),
    }
}

/// Just the game, with this process's environment (the layer's SRL_* pass
/// through); SRL_RUN_LOG: where its console goes.
/// run-css, run-tf2, run-dods, run-hl2dm: the game by its folder in this project.
fn game_to_run(cmd: &str) -> Option<&'static Profile> {
    cmd.strip_prefix("run-").and_then(|g| ALL.into_iter().find(|p| p.lab_folder == g))
}

fn run_game(game: &'static Profile, args: &[String]) -> ExitCode {
    let mut s = session(false);
    let log = std::env::var_os("SRL_RUN_LOG").filter(|l| !l.is_empty()).map(PathBuf::from);
    let launch = srl_runner::game::launch::Launch {
        game,
        args: args.to_vec(),
        log: log.as_deref(),
        env: None,
        size: None,
        detail: srl_runner::game::video::Detail::Maximum,
        msaa: 0,
        hdr: true,
    };
    let mut game = match srl_runner::game::launch::run_game(&mut s, launch) {
        Ok(g) => g,
        Err(e) => return fail(format!("render: {e}")),
    };
    while game.running() {
        if STOP.load(Ordering::Relaxed) {
            game.close(&mut s);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    game.finish(&mut s);
    ExitCode::SUCCESS
}
