// Starting the game for the live viewfinder: a replay's bot held on the clip's start, or a demo paused there.

use super::clock::Clock;
use crate::demo::render::{interp_commands, DemoPlan};
use crate::error::{Kind, RenderError, Result};
use crate::game::install::{find_map, wait_for_no_game};
use crate::game::launch::{run_game, Game, Launch};
use crate::game::profile::{Profile, CSS};
use crate::game::rcon;
use crate::game::video::display_commands;
use crate::replay::file::stub_nav;
use crate::replay::render::{hold_bot, ReplayPlan};
use crate::session::Session;
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// The game window's size: beside the app, the picture's own shape.
pub const WINDOW: (u32, u32) = (1280, 720);

/// The game's frame rate while live (the window shows no more; unlimited only heats the card).
pub(super) const LIVE_FPS: u32 = 240;

/// The clock with the app's port to talk to; no recording: the layer shows the look effects in the
/// window (SRL_CAPTURE_VIEWFINDER) and, on Windows, loads the clock for SRL_CLOCK_LIVE.
fn live_env(
    session: &Session,
    game: &'static Profile,
    map: &str,
    clock: &Clock,
    s: &Settings,
) -> BTreeMap<String, String> {
    let mut e = BTreeMap::new();
    // Always the viewfinder's layer: the look effects can be turned on while the game is open.
    super::look::start_env(session, game, map, s, &mut e);
    // Any rate preloads the clock; with no start file it never takes over the game's time.
    e.insert("SRL_CLOCK_RATE".into(), "1".into());
    e.insert("SRL_CLOCK_LIVE".into(), clock.port().to_string());
    if !s.player_model.is_empty() {
        e.insert("SRL_CLOCK_BODY_MODEL".into(), s.player_model.clone());
    }
    if !game.strata {
        e.insert("SRL_NO_STEAM_SERVER".into(), "1".into());
    }
    // The job's own variables, as a render takes them (tests: SRL_CAPTURE_VIEWFINDER_SNAP).
    for (k, v) in &s.env {
        e.insert(k.clone(), v.clone());
    }
    e
}

/// Where the app wants the game window's top left corner (screen pixels), beside itself.
pub type Place = Option<(i32, i32)>;

/// The game's arguments with the window's place first. Windows centres the window, over the app
/// (2026-11-26 test); the engine takes -x -y. On Linux the window manager places it.
fn placed(mut args: Vec<String>, place: Place) -> Vec<String> {
    if let Some((x, y)) = place.filter(|_| cfg!(windows)) {
        args.splice(0..0, ["-x".to_string(), x.to_string(), "-y".to_string(), y.to_string()]);
    }
    args
}

fn launch<'a>(
    session: &Session,
    game: &'static Profile,
    map: &str,
    args: Vec<String>,
    log: &'a Path,
    clock: &Clock,
    s: &Settings,
) -> Launch<'a> {
    Launch {
        game,
        args,
        log: Some(log),
        env: Some(live_env(session, game, map, clock, s)),
        size: Some(WINDOW),
        detail: s.detail,
        msaa: s.antialias,
        hdr: s.hdr,
    }
}

/// The replay's map with the bot held on the clip's first tick, as a render sets it up.
pub(super) fn replay(
    s: &mut Session,
    plan: &ReplayPlan,
    settings: &Settings,
    clock: &Clock,
    log: &Path,
    place: Place,
) -> Result<Game> {
    let game_dir = s.lab.game_dir(&CSS);
    find_map(s, &CSS, &plan.map, true)?;
    stub_nav(s, &plan.map)?;
    wait_for_no_game(s)?;
    let io = |what: &'static str| move |e| RenderError::io(Kind::Game, what, e);
    std::fs::create_dir_all(game_dir.join("data")).map_err(io("the game folder"))?;
    crate::replay::render::copy_replays(plan, &game_dir)?;
    let rate = plan.tickrate.to_string();
    let args = ["-condebug", "-tickrate", &rate, "+sv_cheats", "1", "+host_framerate", &rate, "+fps_max", &rate]
        .iter()
        .map(|a| a.to_string())
        .chain(crate::replay::race::slot_args(plan.race.len()))
        .chain(["+map".to_string(), plan.map.clone()])
        .collect();
    let mut l = launch(s, &CSS, &plan.map, placed(args, place), log, clock, settings);
    // Trails and name tags: the file the layer loads each time the clock says it changed (live/trails.rs).
    if let Some(env) = l.env.as_mut() {
        env.insert("SRL_CAPTURE_TRAILS".into(), super::trails::file(s).display().to_string());
    }
    let mut game = run_game(s, l)?;
    let set_up = hold_bot(s, plan, settings, Instant::now()).and_then(|_| {
        // Real time from here: the game's own frame time, the followed body hidden in the player's view.
        rcon(s, &[&format!("host_framerate 0; fps_max {LIVE_FPS}; cl_first_person_uses_world_model 0")])
    });
    if let Err(e) = set_up {
        game.close(s);
        game.finish(s);
        return Err(e);
    }
    Ok(game)
}

/// The demo, playing from its start: no script (a seek back plays it again
/// from the start, and a script's skip would fire again); its settings go
/// over the socket once it draws (`demo_settings`).
pub(super) fn demo(
    s: &mut Session,
    plan: &DemoPlan,
    settings: &Settings,
    clock: &Clock,
    log: &Path,
    place: Place,
) -> Result<Game> {
    let game_dir = s.lab.game_dir(plan.game);
    find_map(s, plan.game, &plan.map, true)?;
    wait_for_no_game(s)?;
    let copy = game_dir.join("srllive.dem");
    std::fs::copy(&plan.input, &copy).map_err(|e| RenderError::io(Kind::Game, "copying the demo", e))?;
    let _ = std::fs::remove_file(game_dir.join("srllive.vdm"));
    let tick = plan.tick_interval.to_string();
    let args = ["-condebug", "+sv_cheats", "1", "+host_framerate", &tick, "+playdemo", "srllive"];
    let args = args.iter().map(|a| a.to_string()).collect();
    let l = launch(s, plan.game, &plan.map, placed(args, place), log, clock, settings);
    run_game(s, l)
}

/// A demo's settings, sent once it plays and again after each seek (a seek
/// back plays it again from its start, with the recorder's own settings).
pub(super) fn demo_settings(plan: &DemoPlan, settings: &Settings) -> String {
    let mut c = vec!["exec srl_demo".to_string(), interp_commands(plan.tick_interval).join("; ")];
    let extra = display_commands(settings);
    if !extra.is_empty() {
        c.push(extra);
    }
    c.extend(plan.commands.iter().cloned());
    c.push(format!("host_framerate 0; fps_max {LIVE_FPS}"));
    c.join("; ")
}

/// Until the clock answers (the game has drawn a frame with it), or the game is gone.
pub(super) fn wait_for_clock(s: &Session, game: &mut Game, clock: &Clock, timeout: Duration) -> Result<()> {
    let end = Instant::now() + timeout;
    loop {
        clock.send("hello");
        if clock.heard().iter().any(|h| matches!(h, super::clock::Heard::Frame(_))) {
            return Ok(());
        }
        if !game.running() {
            return Err(RenderError::new(Kind::Game, "the game closed before it was ready (see the log)"));
        }
        if Instant::now() > end {
            return Err(RenderError::new(Kind::Game, "the game didn't answer the viewfinder (is the clock built?)"));
        }
        s.sleep(Duration::from_millis(250))?;
    }
}
