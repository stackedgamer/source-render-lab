// One replay render: the plan from the file, then the game with the srl_replay plugin, then audio and the file.

use crate::error::{Kind, RenderError, Result};
use crate::events::{FileInfo, InputKind};
use crate::game::encoder::capture_args;
use crate::game::install::{find_map, remove_any_case, wait_for_no_game};
use crate::game::launch::{game_env, run_game, wait_for_capture, Game, Launch, Stall};
use crate::game::profile::CSS;
use crate::game::rcon;
use crate::game::video::display_commands;
use crate::overlay::data::Shown;
use crate::overlay::feed::Feeds;
use crate::replay::file::{read_replay, stub_nav};
use crate::replay::output::put_together;
use crate::replay::race::Lined;
use crate::session::Session;
use crate::settings::Settings;
use crate::Rendered;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct ReplayPlan {
    pub input: PathBuf,
    pub out: PathBuf,
    pub map: String,
    /// The replay's own (f32, as stored): the game is launched at it, and
    /// the game's tick length and host_framerate's frame length both come out
    /// as 1.0f / it, so they match for 66.66667 as for 100.
    pub tickrate: f32,
    pub ticks: u64,
    /// The recorded tick the render starts on.
    pub start_frame: u64,
    /// The video's frames, and the clip's seconds of game time (more frames in slow motion).
    pub frames: u64,
    pub seconds: f64,
    pub summary: String,
    /// Made from a demo here (`demo/to_replay.rs`), not recorded by shavit.
    pub converted: bool,
    /// An older format read as 12: what it was and what was worked out.
    pub upgraded: Option<String>,
    /// A race (`replays` in a job file, `race.rs`): every runner lined up,
    /// this replay first; empty for one replay.
    pub race: Vec<Lined>,
    /// For the check: how the race lined up.
    pub notes: Vec<String>,
}

/// The followed replay's bot: the server's first bot, after the player watching it.
pub const BOT_ENTITY: usize = 2;

impl ReplayPlan {
    pub fn info(&self) -> FileInfo {
        let start = self.start_frame as f64 / self.tickrate as f64;
        FileInfo {
            kind: InputKind::Replay,
            game: &crate::game::profile::CSS,
            map: self.map.clone(),
            tickrate: self.tickrate as f64,
            length: self.ticks as f64 / self.tickrate as f64,
            start,
            end: start + self.seconds,
            // An older format: what it was (the app's row says it).
            recorder: self.upgraded.clone(),
            follow: None,
        }
    }

    pub fn what(&self) -> String {
        let a = self.start_frame as f64 / self.tickrate as f64;
        let what = if self.converted { "replay (converted)" } else { "replay" };
        format!("{what} on {}, {:.2}-{:.2} s ({} frames)", self.map, a, a + self.seconds, self.frames)
    }
}

/// Checks a replay job without starting the game and works out what to
/// render. start, end: seconds into the replay (default: all of it).
pub fn prepare(
    s: &mut Session,
    replay: &Path,
    out: &Path,
    settings: &Settings,
    start: Option<f64>,
    end: Option<f64>,
) -> Result<ReplayPlan> {
    let input = std::path::absolute(replay).unwrap_or(replay.to_path_buf());
    let h = read_replay(&input)?;
    let (rate, ticks, fps) = (h.tickrate as f64, h.ticks, settings.fps as u64);
    if !(rate >= 1.0 && rate.is_finite()) {
        return Err(RenderError::new(Kind::NotAReplay, format!("the replay's tickrate is {rate}")));
    }
    let length = ticks as f64 / rate;
    let start_frame = start.map(|t| (t * rate).round_ties_even() as i64).unwrap_or(0);
    if !(0..ticks as i64).contains(&start_frame) {
        let t = start.unwrap_or(0.0);
        return Err(RenderError::new(Kind::BadRange, format!("start {t} s is outside the replay (0-{length:.2} s)")));
    }
    let start_frame = start_frame as u64;
    // The whole rest of the replay ends on a frame boundary, up to one frame
    // past its last tick; the check reports that end and the app sends it
    // back rounded, so an end within that frame means "to the end".
    let to_end = if rate.fract() == 0.0 {
        ((ticks - start_frame) * fps).div_ceil(rate as u64)
    } else {
        // The allowance keeps a whole number of frames whole.
        ((ticks - start_frame) as f64 * fps as f64 / rate - 1e-6).ceil() as u64
    };
    let frames = match end {
        None => to_end,
        Some(e) => {
            if e > length + 1.0 / fps as f64 + 0.005 || e <= start.unwrap_or(0.0) {
                return Err(RenderError::new(
                    Kind::BadRange,
                    format!("end {e} s must be after the start and within the replay (0-{length:.2} s)"),
                ));
            }
            (((e - start.unwrap_or(0.0)) * fps as f64).round_ties_even() as u64).min(to_end)
        }
    };
    // Copied from the CS:S install's maps if it's only there, as for demos.
    find_map(s, &CSS, &h.map, true)?;
    let seconds = frames as f64 / fps as f64;
    // Slow motion: the same game time, more video frames.
    let frames = settings.speed.frames(frames, settings.fps);
    let from = if start_frame > 0 { format!(" from recorded tick {start_frame}") } else { String::new() };
    let slowed = if settings.speed.is_on() { " (speed keys)" } else { "" };
    let upgraded = h.upgraded.as_ref().map(|w| format!(" (read from {w})")).unwrap_or_default();
    let summary = format!(
        "{}, {ticks} ticks at {} tick ({length:.2} s) -> {frames} frames at {fps} fps{from}{slowed}{upgraded}",
        h.map, h.tickrate
    );
    Ok(ReplayPlan {
        input,
        out: std::path::absolute(out).unwrap_or(out.to_path_buf()),
        map: h.map,
        tickrate: h.tickrate,
        ticks,
        start_frame,
        frames,
        seconds,
        summary,
        converted: h.converted,
        upgraded: h.upgraded,
        race: Vec::new(),
        notes: Vec::new(),
    })
}

/// Copies the replays into the game folder's data/ for the plugin, the
/// followed one first, and removes a former race's extra ones: the plugin
/// counts them when the map starts, for spawn points.
pub(crate) fn copy_replays(plan: &ReplayPlan, game_dir: &Path) -> Result<()> {
    let io = |e| RenderError::io(Kind::Game, "copying the replay", e);
    for n in plan.race.len().max(2)..=crate::replay::race::MAX_RUNNERS {
        let _ = std::fs::remove_file(game_dir.join(format!("data/render{n}.replay")));
    }
    let others = plan.race.iter().skip(1).map(|r| &r.file);
    for (p, name) in std::iter::once(&plan.input).chain(others).zip(replay_files(plan)) {
        // In format 12, whatever the file's own (srl_replay reads only that);
        // a demo made into one with the jumps its path shows.
        let (mut bytes, _) = crate::replay::file::replay_bytes(p)?;
        crate::replay::path_jumps::mark(&mut bytes);
        std::fs::write(game_dir.join(name), bytes).map_err(io)?;
    }
    Ok(())
}

pub(super) fn stem(out: &Path) -> PathBuf {
    out.with_extension("")
}

pub(super) fn with_suffix(stem: &Path, suffix: &str) -> PathBuf {
    let mut p = stem.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

/// Renders a prepared replay.
pub fn render(s: &mut Session, plan: &ReplayPlan, settings: &Settings, log: &Path) -> Result<Rendered> {
    let out = &plan.out;
    let stem = stem(out);
    // Before anything is written beside the video (camera paths, trails).
    s.lab.create_output_folders(out)?;
    let game_dir = s.lab.game_dir(&CSS);
    // The replay plugin creates this file when it places the bot, 200 ticks
    // before playback; the layer starts the clock on that frame.
    let clock_file = game_dir.join("srlclock.start");
    let steps_file = game_dir.join("srlsteps.txt");
    let _ = std::fs::remove_file(&clock_file);
    let _ = std::fs::remove_file(&steps_file);
    stub_nav(s, &plan.map)?;
    s.say(plan.summary.clone());
    let (args, encoder) = capture_args(s, settings, &stem)?;
    let tracks = || crate::replay::race::tracks(plan);
    let shown = |st: &Settings, frames: u64| -> std::result::Result<Shown, String> {
        let tracks = tracks()?;
        Ok(if plan.race.is_empty() {
            Shown::of(&tracks[0].0, st, frames)
        } else {
            crate::overlay::race::shown(&tracks, &plan.race, st, frames)
        })
    };
    let (feeds, args) = Feeds::start(s, settings, shown, plan.frames, &stem, args)?;
    let mut clock_files =
        crate::camera::clock_files(settings, &stem, plan.frames, plan.seconds, tracks, Some(BOT_ENTITY))
            .map_err(|e| RenderError::new(Kind::Internal, format!("the camera and speed paths: {e}")))?;
    clock_files.extend(
        crate::trails::files(settings, &stem, plan.frames, plan.seconds, tracks, &plan.race)
            .map_err(|e| RenderError::new(Kind::Internal, format!("the trails: {e}")))?,
    );
    wait_for_no_game(s)?;
    let io = |what: &'static str| move |e| RenderError::io(Kind::Game, what, e);
    std::fs::create_dir_all(game_dir.join("data")).map_err(io("the game folder"))?;
    copy_replays(plan, &game_dir)?;
    remove_any_case(&game_dir, "srlmovie.wav");
    let video = with_suffix(&stem, ".video.mkv");
    let rate = plan.tickrate.to_string();
    let mut env = game_env(s, &CSS, &plan.map, settings, &args, &video, plan.frames, &clock_file);
    env.extend(clock_files.iter().cloned());
    let launch = || Launch {
        game: &CSS,
        args: ["-condebug", "-tickrate", &rate, "+sv_cheats", "1", "+host_framerate", &rate, "+fps_max", &rate]
            .iter()
            .map(|a| a.to_string())
            .chain(crate::replay::race::slot_args(plan.race.len()))
            .chain(["+map".to_string(), plan.map.clone()])
            .collect(),
        log: Some(log),
        env: Some(env.clone()),
        size: Some((settings.width, settings.height)),
        detail: settings.detail,
        msaa: settings.antialias,
        hdr: settings.hdr,
    };
    let (mut game, t_launch) = start_answering(s, launch)?;
    let played = play(s, &mut game, plan, settings, log, t_launch);
    // The engine's own shutdown takes about 2 s; the files are put together
    // meanwhile, once the layer's encoder is done.
    let made = played.and_then(|steps_in_game| {
        game.ask_to_quit();
        wait_for_encoder(s, &mut game, log)?;
        put_together(s, plan, settings, feeds, encoder, steps_in_game)
    });
    game.close(s);
    game.finish(s);
    let made = made?;
    stage(s, t_launch, "done");
    Ok(made)
}

/// The game started and answering rcon. Rarely (Windows, about one start in
/// thirty) it hangs while loading, before its server is up: it's closed and
/// started once more rather than failing the render.
fn start_answering<'a>(s: &mut Session, launch: impl Fn() -> Launch<'a>) -> Result<(Game, Instant)> {
    let mut game = run_game(s, launch())?;
    let t_launch = Instant::now();
    if crate::game::rcon::rcon(&["status"], RCON_FIRST_ANSWER, &|| s.stopped()).is_ok() {
        return Ok((game, t_launch));
    }
    game.close(s);
    game.finish(s);
    s.check_stop()?;
    s.say(format!("the game didn't answer in {} s; starting it again", RCON_FIRST_ANSWER.as_secs()));
    wait_for_no_game(s)?;
    Ok((run_game(s, launch())?, Instant::now()))
}

/// A cold start answers in about 26 s on Windows, a warm one in 4.
const RCON_FIRST_ANSWER: Duration = Duration::from_secs(60);

/// Until the layer's log says its encoder is done (it stops recording a
/// little before; the game may be quitting by now).
fn wait_for_encoder(s: &mut Session, game: &mut Game, log: &Path) -> Result<()> {
    let done = || String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).contains("[srl-capture] done");
    let mut stall = Stall::after_recording();
    while !done() {
        if !game.running() && !done() {
            return Err(RenderError::new(Kind::Game, "the game exited before the video was finished (see the log)"));
        }
        stall.check(game)?;
        s.sleep(SETUP_POLL)?;
    }
    Ok(())
}

/// How often setup asks whether the bot is in the restarted round: the game
/// runs it faster than real time.
const SETUP_POLL: Duration = Duration::from_millis(50);

fn stage(s: &mut Session, t_launch: Instant, what: &str) {
    s.say(format!("+{:.2}s {what}", t_launch.elapsed().as_secs_f64()));
}

/// The game's part: set up over rcon, arm the plugin, wait for the recording.
/// Returns whether the footsteps were played in the game.
fn play(
    s: &mut Session,
    game: &mut Game,
    plan: &ReplayPlan,
    settings: &Settings,
    log: &Path,
    t_launch: Instant,
) -> Result<bool> {
    hold_bot(s, plan, settings, t_launch)?;
    // Threaded drawing: on well before the clock starts (it can't change once
    // it runs), off again after the recording (the game crashes when it quits
    // with it on).
    if settings.threaded() {
        rcon(s, &["mat_queue_mode 2"])?;
    }
    let cvars = rcon(
        s,
        &["mat_queue_mode; snd_noextraupdate; snd_mute_losefocus; cl_drawhud; r_drawviewmodel; \
           cl_showtextmsg; cl_showpos; cl_ragdoll_physics_enable; sv_clockcorrection_msecs; host_framerate; \
           mat_antialias; mat_aaquality; mat_hdr_level; mat_forceaniso; r_lod; r_waterforceexpensive; mat_colorcorrection; r_shadowrendertotexture; \
           mat_forcehardwaresync"],
    )?;
    for line in cvars.lines().filter(|l| l.starts_with('"')) {
        s.say(line.to_string());
    }
    // The plugin starts playback and the movie on the next server tick, in
    // the same frame; the layer starts when the wav appears. start_tick: the
    // server tick playback starts on, the same in every render (setup ends
    // well before it). fps_max goes back to 0 first, so the wait runs at full
    // speed, and before the game-time clock starts, which a frame limit would
    // stall. The plugin raises host_framerate to the render's 60 ticks before.
    let steps_in_game = if settings.steps_in_game { "1" } else { "0" };
    let fall_damage = if settings.fall_damage_sound { "1" } else { "0" };
    let armed = rcon(
        s,
        &[&format!(
            "fps_max 0; srl_replay_framerate {}; srl_replay_movie_delay {}; srl_replay_steps_file srlsteps.txt; \
             srl_replay_steps_in_game {steps_in_game}; srl_replay_fall_damage {fall_damage}; srl_replay_arm {} startmovie srlmovie wav",
            settings.fps * settings.blur_samples,
            settings.movie_delay_ticks_at(plan.tickrate as f64),
            settings.start_tick
        )],
    )?;
    let armed: Vec<&str> = armed.lines().filter(|l| l.contains("srl_replay")).collect();
    let armed = armed.join("\n");
    s.say(if armed.is_empty() { "no answer from srl_replay".to_string() } else { armed.clone() });
    stage(s, t_launch, "armed");
    if !armed.contains("armed:") {
        return Err(RenderError::new(Kind::Game, "couldn't arm the replay"));
    }
    // No steps file from the plugin: the game plays them.
    let wrote_steps = armed.split("wrote ").skip(1).any(|r| {
        let digits = r.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && r[digits..].starts_with(" footsteps")
    });
    let in_game = settings.steps_in_game || !wrote_steps;
    let start = Instant::now();
    wait_for_capture(s, game, log, false, plan.seconds)?;
    stage(s, t_launch, "recording finished");
    s.say(format!("recorded in {:.0}s", start.elapsed().as_secs_f64()));
    // One command line, so the status (game time since the start) and the
    // end of the wav come from the same frame.
    for line in rcon(s, &["srl_replay_status; endmovie"])?.lines().filter(|l| l.contains("srl_replay")) {
        s.say(line.trim().to_string());
        // The server's tick isn't the replay's: srl_tickrate didn't set it (the
        // Windows zips of 2026-11-26). The video plays on, between recorded ticks.
        if line.contains("following game time") {
            s.say("WARNING: the server's tick rate isn't the replay's: srl_tickrate didn't set it, so the replay plays between its recorded ticks, not tick for tick");
        }
    }
    if settings.threaded() {
        rcon(s, &["mat_queue_mode 0"])?;
        s.sleep(Duration::from_millis(300))?; // a few frames for the game to switch back
    }
    Ok(in_game)
}

/// The game set up for the replay, as for a render: the round restarted, the
/// bot in it, the display settings, the replay loaded and the bot held on the
/// clip's first tick (also the live viewfinder's start, `live/`).
pub(crate) fn hold_bot(s: &mut Session, plan: &ReplayPlan, settings: &Settings, t_launch: Instant) -> Result<()> {
    let rate = plan.tickrate;
    rcon(s, &["status"])?;
    stage(s, t_launch, "the game answers rcon");
    // Setup runs at one game frame per server tick (host_framerate =
    // tickrate). The round restart and the bot's joining are counted in game
    // time, so they run without a frame limit (2 s sooner); the rest of setup
    // runs with fps_max = host_framerate, game time at about real time, so
    // setup ends near the same server tick (a few hundred, well before the
    // start) whatever the settings. The plugin raises host_framerate to the
    // render's rate on a fixed tick shortly before the start.
    // One bot per replay (srl_render.cfg asks for one); the plugin gave their
    // team enough spawn points when the map started (from the copied replays).
    let bots = plan.race.len().max(1);
    let before = rcon(
        s,
        &[
            "exec srl_render",
            &format!("bot_quota {bots}"),
            &format!("host_framerate {rate}"),
            "fps_max 0",
            "srl_replay_rounds",
            "mp_restartgame 1",
        ],
    )?;
    let before = rounds(&before).ok_or_else(|| {
        RenderError::new(Kind::Game, "srl_replay has no srl_replay_rounds (run replay-plugin/build.sh)")
    })?;
    // Ready when the bot has joined and the restarted round has begun (it
    // respawns the bot); checked often, so no time is lost to a fixed pause.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let now = rcon(s, &["status", "srl_replay_rounds"])?;
        if now.matches(" BOT ").count() >= bots && rounds(&now).is_some_and(|n| n > before) {
            break;
        }
        if Instant::now() > deadline {
            return Err(RenderError::new(Kind::Game, "the bot didn't join the restarted round in 30 s"));
        }
        s.sleep(SETUP_POLL)?;
    }
    rcon(s, &[&format!("fps_max {rate}")])?;
    stage(s, t_launch, "the bot is in the game");
    // srl_tickrate says at load whether 100 tick took; on Windows only the game's console.log (-condebug) has
    // it, which every launch adds to: the last such line is this launch's.
    if cfg!(windows) {
        let console = std::fs::read(s.lab.game_dir(&CSS).join("console.log")).unwrap_or_default();
        if let Some(line) = String::from_utf8_lossy(&console).lines().rfind(|l| l.contains("[srl_tickrate]")) {
            s.say(line.trim().to_string());
        }
    }
    // Extra console commands (HUD, viewmodel, the settings' commands), after cfg/srl_render.cfg.
    let display = display_commands(settings);
    if !display.is_empty() {
        rcon(s, &[&display])?;
    }
    // The recorded tick the render starts on, and the weapon: one for the bot
    // to hold (empty: its knife), firing as the player did only with
    // weapon_fire (booster maps); otherwise no attacks, so no weapon sounds.
    // A race: the others' footsteps (before the load, which works them out),
    // what a finished one does, where each is at the start and their colours.
    let mut c = vec![
        format!("srl_replay_weapon \"{}\"", settings.weapon),
        format!("srl_replay_weapon_fire {}", settings.weapon_fire as u8),
    ];
    if !plan.race.is_empty() {
        c.push(format!("srl_replay_ghost_sound {}", settings.ghost_sound));
        c.push(format!("srl_replay_ghost_vanish {}", settings.ghost_vanish as u8));
    }
    // By count: a long race's file names don't fit one command line.
    c.push(format!("srl_replay_load_race {}", replay_files(plan).len()));
    c.extend(crate::replay::race::commands(plan, &settings.camera));
    let observed = crate::camera::whom::observed(
        &settings.camera.with_freezes(&settings.speed),
        &settings.speed.timeline(plan.seconds),
        plan.frames as f64 / settings.fps as f64,
    );
    if !observed.is_empty() {
        let at = |g: f64| plan.start_frame as f64 + g * plan.tickrate as f64;
        let list: Vec<String> = observed.iter().map(|&(g, k)| format!("{:.3} {}", at(g), k + 1)).collect();
        c.push(format!("srl_replay_observe {}", list.join(" ")));
    }
    c.push(format!("srl_replay_prepare {}", plan.start_frame));
    let prepared = rcon(s, &c.iter().map(String::as_str).collect::<Vec<_>>())?;
    // What the plugin did (the weapon given, or why not): the game's console
    // isn't in the log on Windows.
    for line in prepared.lines().filter(|l| l.contains("[srl_replay]")) {
        s.say(line.trim().to_string());
    }
    Ok(())
}

/// The replays' paths in the game folder (`copy_replays`).
fn replay_files(plan: &ReplayPlan) -> Vec<String> {
    (1..=plan.race.len().max(1))
        .map(|i| if i == 1 { "data/render.replay".to_string() } else { format!("data/render{i}.replay") })
        .collect()
}

/// The count in srl_replay_rounds' answer.
fn rounds(text: &str) -> Option<u32> {
    text.lines().find_map(|l| l.split("[srl_replay] rounds started: ").nth(1)).and_then(|n| n.trim().parse().ok())
}
