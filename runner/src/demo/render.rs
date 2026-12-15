// One demo render: the plan from the file, the engine's demo script (.vdm) for the timing, then the game.

use crate::demo::follow::find_player;
use crate::demo::header::{console_commands, read_header, views, Header};
use crate::demo::net::Demo;
use crate::demo::to_replay::Who;
use crate::error::{Kind, RenderError, Result};
use crate::events::{FileInfo, Follow, InputKind};
use crate::game::encoder::capture_args;
use crate::game::install::{find_any_case, find_map, remove_any_case, wait_for_no_game};
use crate::game::launch::{game_env, run_game, wait_for_capture, Launch};
use crate::game::mux::mux;
use crate::game::profile::Profile;
use crate::game::video::display_commands;
use crate::overlay::data::{one_follow, one_track, Track};
use crate::overlay::feed::Feeds;
use crate::session::Session;
use crate::settings::Settings;
use crate::Rendered;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct DemoPlan {
    /// The game it was recorded in (its header's game directory).
    pub game: &'static Profile,
    pub input: PathBuf,
    pub out: PathBuf,
    pub map: String,
    /// Ticks per second (66.666… for 66 tick) and seconds per tick, as the server ran.
    pub tickrate: f64,
    pub tick_interval: f32,
    pub start: i64,
    pub end: i64,
    /// The video's frames, and the clip's seconds of game time (more frames in slow motion).
    pub frames: u64,
    pub seconds: f64,
    /// The first and last ticks with a camera.
    pub first_tick: i64,
    pub last_tick: i64,
    /// Console commands 40 ticks before the start (who to follow, the settings' demo_commands).
    pub commands: Vec<String>,
    pub follow: Option<Follow>,
    /// The followed player's entity (for the overlays' speed).
    pub follow_entity: Option<usize>,
    /// With camera keys: the entity the camera goes round (the followed player).
    pub camera_entity: Option<usize>,
    /// The clock carries the recorder's view between the demo's ticks
    /// (`smooth_demo_camera`): a player's own demo without camera keys.
    pub smooth_view: bool,
    pub warnings: Vec<String>,
    pub header: Header,
    /// Byte offsets of recorded menu commands, blanked in the game's copy.
    pub blank: Vec<usize>,
    pub summary: String,
}

impl DemoPlan {
    pub fn info(&self) -> FileInfo {
        FileInfo {
            kind: InputKind::Demo,
            game: self.game,
            map: self.map.clone(),
            tickrate: self.tickrate,
            length: self.header.ticks as f64,
            start: self.start as f64,
            end: self.end as f64,
            recorder: Some(self.header.client.clone()),
            follow: self.follow.as_ref().map(|f| f.name.clone()),
        }
    }

    pub fn what(&self) -> String {
        let f = self.follow.as_ref().map(|f| format!(", following {}", f.name)).unwrap_or_default();
        format!("demo on {}, ticks {}-{} ({} frames){f}", self.map, self.start, self.end, self.frames)
    }
}

/// Recorded console commands that open something over the picture.
const MENU_COMMANDS: &[&str] = &["gameui_activate", "toggleconsole", "showconsole", "+showscores"];

/// Checks a demo job without starting the game and works out what to render
/// (start, end: demo ticks; player: whom a SourceTV demo follows).
pub fn prepare(
    s: &mut Session,
    demo: &Path,
    out: &Path,
    settings: &Settings,
    start: Option<i64>,
    end: Option<i64>,
    player: Option<&str>,
) -> Result<DemoPlan> {
    let input = std::path::absolute(demo).unwrap_or(demo.to_path_buf());
    let name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bad = |e: String| RenderError::new(Kind::NotADemo, format!("{name}: {e}"));
    let bytes = std::fs::read(&input).map_err(|e| RenderError::io(Kind::MissingInput, &name, e))?;
    let h = read_header(&bytes).map_err(bad)?;
    let game = Profile::of_demo(&h.game)
        .ok_or_else(|| bad(format!("recorded in \"{}\"; {} demos can be rendered", h.game, Profile::demo_names())))?;
    // Momentum 0.10.10 (2026-12-02) has no playdemo; its own replays (.mtv) render.
    if game.strata {
        return Err(bad(format!("a {} demo, which the game can't play any more; render its .mtv replay", game.name)));
    }
    let cam = views(&bytes, &h).map_err(bad)?;
    let demo_data = Demo { bytes, header: h.clone() };
    let interval = demo_data.tick_interval().map_err(bad)?;
    let bytes = &demo_data.bytes;
    // As the decimal the server was given (0.01, not the float just under it),
    // so whole tick rates keep whole frame counts.
    let seconds_per_tick: f64 = interval.to_string().parse().unwrap_or(interval as f64);
    let rate = 1.0 / seconds_per_tick;
    let (Some(&first), Some(&last)) = (cam.keys().next(), cam.keys().next_back()) else {
        return Err(RenderError::new(Kind::NotADemo, "the demo holds no playable ticks"));
    };
    let (first, last) = (first as i64, last as i64);
    // Room before the start for the skip, the rate change and the clock; and
    // the last two ticks kept free for the stop.
    let (first_ok, last_ok) = (first + 70, last - 2);
    let start = start.unwrap_or(first_ok);
    let end = end.unwrap_or(last_ok);
    if !(first_ok <= start && start < end && end <= last_ok) {
        return Err(RenderError::new(
            Kind::BadRange,
            format!("start and end must be within demo ticks {first_ok}-{last_ok} (got {start}-{end})"),
        ));
    }
    let fps = settings.fps as i64;
    // The allowance keeps a whole number of frames whole (0.015 is not exact in binary).
    let frames = ((end - start) as f64 * seconds_per_tick * fps as f64 + 1e-6).floor() as u64;
    let seconds = frames as f64 / fps as f64;
    // Slow motion: the same game time, more video frames.
    let frames = settings.speed.frames(frames, settings.fps);
    if (settings.camera.is_on() || settings.speed.is_on()) && !game.srl_tickrate {
        return Err(RenderError::new(
            Kind::BadJob,
            format!("camera and speed keys need srl_tickrate, which {} demos don't have yet", game.name),
        ));
    }
    find_map(s, game, &h.map, false)?;
    let sourcetv = h.client == "SourceTV Demo";
    let mut commands = settings.demo_commands.clone();
    let mut warnings = vec![];
    let mut follow = None;
    let mut follow_entity = None;
    match player.map(str::trim).filter(|p| !p.is_empty()) {
        Some(who) => {
            if !sourcetv {
                return Err(RenderError::new(
                    Kind::NoPlayer,
                    format!("only SourceTV demos can follow a player; this demo is {}'s own view", h.client),
                ));
            }
            let p = find_player(s, &input, who, start, end)?;
            // By user id: names can hold spaces and quotes, which the demo
            // script's quoted commands line can't carry.
            commands.insert(0, format!("spec_mode 4; spec_player {}", p.userid));
            follow_entity = Some(p.entity);
            follow = Some(Follow { name: p.name, userid: p.userid, steamid: p.steamid });
        }
        None if sourcetv && settings.camera.is_on() => {
            return Err(RenderError::new(Kind::NoPlayer, "camera keys in a SourceTV demo need a \"player\" to follow"));
        }
        None if sourcetv && commands.is_empty() => {
            warnings.push("SourceTV demo without a player to follow: the video shows SourceTV's own camera".into());
        }
        None => {}
    }
    // The camera keys' anchor: where the game draws the followed player.
    let camera_entity = match (settings.camera.is_on(), sourcetv) {
        (false, _) => None,
        (true, true) => {
            if settings.camera.uses_own_view() {
                return Err(RenderError::new(
                    Kind::BadJob,
                    "\"first_person\" camera keys don't work in SourceTV demos yet (its own view there is a chase camera); use chase or orbit",
                ));
            }
            // Chase mode draws the followed player (first person hides them).
            if let Some(c) = commands.first_mut() {
                *c = c.replace("spec_mode 4", "spec_mode 5");
            }
            follow_entity
        }
        (true, false) => {
            let camera = cam.iter().map(|(t, (o, _))| (*t, o.map(|v| v as f64))).collect();
            Some(crate::demo::follow::recorder_view(s, &input, &camera, start, end)?)
        }
    };
    if sourcetv && settings.overlays.keys.is_some() {
        warnings.push("SourceTV demos don't record keys: no keys overlay".into());
    }
    if sourcetv && follow.is_none() && settings.overlays.speed.is_some() {
        warnings.push("no player followed: no speed overlay".into());
    }
    // Menus the recorder opened (Escape, the console, the scoreboard):
    // playback opens them again, which covers the picture and stops the
    // engine's movie audio (docs/demos.md). They're blanked in the copy of the
    // demo the game plays.
    let mut blank = vec![];
    for (tick, text, at) in console_commands(bytes, &h).map_err(bad)? {
        let word = text.split_whitespace().next().unwrap_or("").to_lowercase();
        if MENU_COMMANDS.contains(&word.as_str()) && start - 100 <= tick as i64 && tick as i64 <= end {
            blank.push(at);
            warnings.push(format!("the recorder opened a menu (\"{word}\") at tick {tick}; left out of the render"));
        }
    }
    let m = (h.seconds as f64 / 60.0).floor();
    let sec = h.seconds as f64 - m * 60.0;
    let following =
        follow.as_ref().map(|f| format!(", following {} (user id {})", f.name, f.userid)).unwrap_or_default();
    let summary = format!(
        "demo: {}, player {}, {} ticks at {} tick ({}:{sec:05.2}); ticks {start}-{end} -> {frames} frames at {fps} fps{following}",
        h.map, h.client, h.ticks, (rate * 1000.0).round() / 1000.0, m as i64
    );
    Ok(DemoPlan {
        game,
        input,
        out: std::path::absolute(out).unwrap_or(out.to_path_buf()),
        map: h.map.clone(),
        tickrate: rate,
        tick_interval: interval,
        start,
        end,
        frames,
        seconds,
        camera_entity,
        smooth_view: settings.smooth_demo_camera && !sourcetv && !settings.camera.is_on() && settings.clock,
        first_tick: first,
        last_tick: last,
        commands,
        follow,
        follow_entity,
        warnings,
        header: h,
        blank,
        summary,
    })
}

pub(crate) enum Action {
    Commands(String),
    Skip(i64),
}

/// The longest command line a PlayCommands action keeps: the engine cuts the
/// rest off silently (found 2026-11-21, when the best-quality commands pushed a
/// SourceTV demo's spec_player past it and the camera followed nobody).
const PLAY_COMMANDS_MAX: usize = 250;

/// The engine's demo script (<demo>.vdm, read by playdemo): console commands
/// and a skip ahead at given demo ticks. Long command lines become several
/// actions on the same tick, run in order.
pub(crate) fn vdm(actions: Vec<(i64, Action)>) -> String {
    let mut actions: Vec<(i64, Action)> = actions
        .into_iter()
        .flat_map(|(tick, a)| match a {
            Action::Commands(c) => command_lines(&c).into_iter().map(|c| (tick, Action::Commands(c))).collect(),
            skip => vec![(tick, skip)],
        })
        .collect();
    actions.sort_by_key(|a| a.0);
    let mut l = vec!["demoactions".to_string(), "{".to_string()];
    for (i, (tick, a)) in actions.iter().enumerate() {
        let i = i + 1;
        l.push(format!("\t\"{i}\""));
        l.push("\t{".into());
        match a {
            Action::Skip(to) => l.extend([
                "\t\tfactory \"SkipAhead\"".to_string(),
                format!("\t\tname \"skip{i}\""),
                format!("\t\tstarttick \"{tick}\""),
                format!("\t\tskiptotick \"{to}\""),
            ]),
            Action::Commands(c) => l.extend([
                "\t\tfactory \"PlayCommands\"".to_string(),
                format!("\t\tname \"cmd{i}\""),
                format!("\t\tstarttick \"{tick}\""),
                format!("\t\tcommands \"{c}\""),
            ]),
        }
        l.push("\t}".into());
    }
    l.push("}".into());
    l.join("\n") + "\n"
}

/// "a; b; c" in lines of at most PLAY_COMMANDS_MAX, split between commands
/// (a single longer command stays whole).
fn command_lines(commands: &str) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for c in commands.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        match lines.last_mut() {
            Some(l) if l.len() + 2 + c.len() <= PLAY_COMMANDS_MAX => {
                l.push_str("; ");
                l.push_str(c);
            }
            _ => lines.push(c.to_string()),
        }
    }
    lines
}

/// The player's interpolation at two of the demo's ticks. Playback shows the
/// recorder's camera cl_interp_ratio / cl_updaterate in the past, and on some
/// frames the newest update unsmoothed instead: at a game's default 0.1 s
/// (Momentum, TF2's 20 updates) the camera jumped about 7 ticks ahead for 2-3
/// frames now and then and came back. Run again 40 ticks before the start, as
/// the recorder's own settings run in playback.
pub(crate) fn interp_commands(tick_interval: f32) -> [String; 3] {
    let rate = (1.0 / tick_interval as f64).round() as u32;
    [format!("cl_updaterate {rate}"), "cl_interp 0".into(), "cl_interp_ratio 2".into()]
}

/// Renders a prepared demo. The engine's demo script does the timing, as no
/// server runs during playback: skip to shortly before the start, raise
/// host_framerate to the render's rate, start the clock, startmovie on the
/// start tick, endmovie and quit at the end. The audio is the demo's own.
pub fn render(s: &mut Session, plan: &DemoPlan, settings: &Settings, log: &Path) -> Result<Rendered> {
    let out = &plan.out;
    let stem = out.with_extension("");
    // Before anything is written beside the video (camera paths).
    s.lab.create_output_folders(out)?;
    let suffix = |x: &str| {
        let mut p = stem.as_os_str().to_owned();
        p.push(x);
        PathBuf::from(p)
    };
    let game_dir = s.lab.game_dir(plan.game);
    let (fps, mult, tick) = (settings.fps as i64, settings.blur_samples as i64, plan.tick_interval);
    // 5 s of demo time, in ticks.
    let five_seconds = (5.0 / tick as f64).round() as i64;
    let (start, end, first, last) = (plan.start, plan.end, plan.first_tick, plan.last_tick);
    // The wav stops on the frame endmovie runs and can miss the last few ms
    // of sound (TF2: 21 ms, padded with silence); ending it 50 ms of demo time
    // late gives it all, and the mux cuts the rest to the video's length.
    let wav_end = (end + (0.05 / tick as f64).ceil() as i64).min(last).max(end);
    // host_writeconfig writes this file on a fixed demo tick shortly before
    // the start; the clock starts on that frame, before the recording.
    let clock_file = game_dir.join("cfg").join("srlclock.cfg");
    find_map(s, plan.game, &plan.map, true)?;
    s.say(plan.summary.clone());
    let (args, encoder) = capture_args(s, settings, &stem)?;
    // The gain's jumps from the demo's ground flag and keys, as its replay would carry them.
    let ground = settings.overlays.shows_gain().then(|| plan.follow.as_ref().map(|f| Who::UserId(f.userid)));
    let track = || {
        let demo = Demo::open(&plan.input)?;
        let t = Track::from_demo(&demo, start, end, plan.follow_entity)?;
        Ok(match ground {
            Some(who) => t.with_demo_ground(&demo, who),
            None => t,
        })
    };
    let (feeds, args) = Feeds::start(s, settings, one_track(track), plan.frames, &stem, args)?;
    let track = || Ok(vec![one_follow(Track::from_demo(&Demo::open(&plan.input)?, start, end, plan.follow_entity)?)]);
    let clock_files = crate::camera::clock_files(settings, &stem, plan.frames, plan.seconds, track, plan.camera_entity)
        .map_err(|e| RenderError::new(Kind::Internal, format!("the camera and speed paths: {e}")))?;
    wait_for_no_game(s)?;
    let io = |what: &'static str| move |e| RenderError::io(Kind::Game, what, e);
    let _ = std::fs::remove_file(&clock_file);
    remove_any_case(&game_dir, "srlmovie.wav");
    let copy = game_dir.join("srldemo.dem");
    std::fs::copy(&plan.input, &copy).map_err(io("copying the demo"))?;
    if !plan.blank.is_empty() {
        // The menu commands, made empty in the copy (same length, so nothing moves).
        let mut f = std::fs::OpenOptions::new().write(true).open(&copy).map_err(io("the demo's copy"))?;
        for &at in &plan.blank {
            f.seek(SeekFrom::Start(at as u64)).and_then(|_| f.write_all(&[0])).map_err(io("the demo's copy"))?;
        }
    }
    // Extra console commands (HUD, viewmodel, the settings' commands) after
    // cfg/srl_demo.cfg. demo_quitafterplayback: if the demo ends before the
    // script's quit.
    let extra = display_commands(settings);
    let with_extra = |base: &str| if extra.is_empty() { base.to_string() } else { format!("{base}; {extra}") };
    // Threaded drawing goes on at launch, before the clock can start (it
    // can't change once it runs: a demo rendered from its first ticks starts
    // the clock about 20 ticks in, and on Windows that beat a first-tick
    // switch and froze the game), and off again with the movie: the game
    // crashes when it quits with it on.
    let threaded = settings.threaded() && plan.game.srl_tickrate;
    if !plan.game.srl_tickrate {
        s.say(format!("{}: no srl_tickrate yet, so no frame skipping or threaded drawing (slower)", plan.game.name));
    }
    let queue_off = if threaded { "; mat_queue_mode 0" } else { "" };
    let beeps = std::env::var("SRL_TEST_BEEPS").ok().and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0);
    // The test beep loaded at the first tick, not on its first play.
    let preload = if beeps.is_some() { "; play buttons/blip1.wav" } else { "" };
    let interp = interp_commands(tick).join("; ");
    let first_commands = with_extra(&format!("demo_quitafterplayback 1; exec srl_demo; {interp}")) + preload;
    let mut actions = vec![(first + 1, Action::Commands(first_commands))];
    if start - 100 > first + 2 {
        actions.push((first + 2, Action::Skip(start - 100)));
    }
    let mut at_start: Vec<String> = vec!["exec srl_demo".into(), interp];
    if !extra.is_empty() {
        at_start.push(extra.clone());
    }
    at_start.extend(plan.commands.iter().cloned());
    actions.extend([
        // One game frame per tick up to here (host_framerate = the tick's
        // length from launch); the render's rate from 60 ticks before the start.
        (start - 60, Action::Commands(format!("host_framerate {}", fps * mult))),
        (start - 50, Action::Commands("host_writeconfig srlclock".into())),
        // 40 ticks before the start: the display settings again (the
        // recorder's own, e.g. a typed cl_drawhud 0, run in playback after the
        // first tick's) and interpolation, whom a SourceTV demo follows, and demo_commands.
        (start - 40, Action::Commands(at_start.join("; "))),
        (start, Action::Commands("startmovie srlmovie wav".into())),
        // The game quits itself (no server runs, so no rcon), but only once
        // the layer has finished writing: back to one frame per tick after
        // the end, then quit 5 s of demo time later (or at the demo's end).
        (wav_end, Action::Commands(format!("endmovie; host_framerate {tick}{queue_off}"))),
    ]);
    // The game ignores spec_player while its target isn't alive (TF2 checks), and a clip
    // taken from a player's line can start on the tick they respawn: asked again every
    // other tick until just past the start (the check allows SLACK ticks there). Once
    // followed, asking again changes nothing.
    if let Some(f) = &plan.follow {
        let until = start + 2 * crate::demo::follow::SLACK as i64;
        actions.extend(
            (start - 38..=until).step_by(2).map(|t| (t, Action::Commands(format!("spec_player {}", f.userid)))),
        );
    }
    if end + five_seconds < last {
        actions.push((end + five_seconds, Action::Commands("quit".into())));
    }
    // Sound timing tests (SRL_TEST_BEEPS=<ticks>): a beep on
    // the start tick and every that many ticks after it.
    if let Some(every) = beeps {
        actions.extend(
            (start..end).step_by(every as usize).map(|t| (t, Action::Commands("play buttons/blip1.wav".into()))),
        );
    }
    std::fs::write(game_dir.join("srldemo.vdm"), vdm(actions)).map_err(io("the demo script"))?;
    let video = suffix(".video.mkv");
    let launch = Launch {
        game: plan.game,
        args: {
            let mut a = vec!["-condebug".into(), "+host_framerate".into(), tick.to_string()];
            if threaded {
                a.extend(["+mat_queue_mode".into(), "2".into()]);
            }
            a.extend(["+playdemo".into(), "srldemo".into()]);
            a
        },
        log: Some(log),
        env: Some({
            let mut env = game_env(s, plan.game, &plan.map, settings, &args, &video, plan.frames, &clock_file);
            env.extend(clock_files.iter().cloned());
            if plan.smooth_view {
                env.insert("SRL_CLOCK_SMOOTH_VIEW".into(), tick.to_string());
            }
            env
        }),
        size: Some((settings.width, settings.height)),
        detail: settings.detail,
        msaa: settings.antialias,
        hdr: settings.hdr,
    };
    let mut game = run_game(s, launch)?;
    let t_launch = Instant::now();
    let t_wait = Instant::now();
    let recorded = wait_for_capture(s, &mut game, log, true, plan.seconds);
    if recorded.is_ok() {
        s.say(format!("+{:.2}s recording finished", t_launch.elapsed().as_secs_f64()));
        s.say(format!("recorded in {:.0}s", t_wait.elapsed().as_secs_f64()));
        // The script's quit, 5 s of demo time after the end.
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until && game.running() && !s.stopped() {
            std::thread::sleep(Session::POLL);
        }
    }
    if game.running() {
        s.say("the game didn't quit from the demo script; closing it");
        game.terminate();
    }
    game.finish(s);
    recorded?;

    let wav = find_any_case(&game_dir, "srlmovie.wav")
        .ok_or_else(|| RenderError::new(Kind::Audio, "the engine wrote no wav"))?;
    std::fs::copy(&wav, suffix(".wav")).map_err(|e| RenderError::io(Kind::Audio, "copying the audio", e))?;
    if settings.hash {
        std::fs::rename(&video, suffix(".md5")).map_err(io("the frame hashes"))?;
        s.say(format!("wrote {0}.md5 and {0}.wav", stem.display()));
        let mut files = vec![suffix(".md5"), suffix(".wav")];
        if settings.lossless {
            files.push(suffix(".ll.mkv"));
        }
        files.extend(feeds.finish(s)?);
        return Ok(Rendered { files, frames: plan.frames, encoder });
    }
    crate::camera::stretch_sound(s, settings, &suffix(".wav"), plan.frames, plan.seconds)?;
    mux(s, &video, &suffix(".wav"), out, settings.audio_delay_ms)?;
    s.say(format!("+{:.2}s file written", t_launch.elapsed().as_secs_f64()));
    s.say(format!("wrote {}", out.display()));
    let files = [out.clone(), suffix(".wav")].into_iter().chain(feeds.finish(s)?).collect();
    Ok(Rendered { files, frames: plan.frames, encoder })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_script() {
        let v = vdm(vec![(500, Action::Commands("startmovie srlmovie wav".into())), (12, Action::Skip(400))]);
        assert!(v.starts_with("demoactions\n{\n\t\"1\"\n\t{\n\t\tfactory \"SkipAhead\"\n\t\tname \"skip1\""));
        assert!(
            v.contains("\t\tname \"cmd2\"\n\t\tstarttick \"500\"\n\t\tcommands \"startmovie srlmovie wav\"\n\t}\n}\n")
        );
    }

    #[test]
    fn long_command_lines_are_split_between_commands() {
        let long = (0..40).map(|i| format!("cvar_{i} 1")).collect::<Vec<_>>().join("; ") + "; spec_player 11";
        let v = vdm(vec![(100, Action::Commands(long)), (200, Action::Commands("quit".into()))]);
        let lines: Vec<&str> = v.lines().filter(|l| l.contains("commands")).collect();
        assert!(lines.len() > 2, "{v}");
        assert!(lines.iter().all(|l| l.len() <= PLAY_COMMANDS_MAX + 13), "{v}");
        assert!(lines[lines.len() - 2].ends_with("; spec_player 11\""), "{v}");
        assert!(v.matches("starttick \"100\"").count() == lines.len() - 1, "{v}");
        assert!(v.contains("cvar_39 1"));
    }

    #[test]
    fn two_ticks_of_interpolation_at_the_demo_rate() {
        assert_eq!(interp_commands(1.0 / 66.666_67), ["cl_updaterate 67", "cl_interp 0", "cl_interp_ratio 2"]);
        assert_eq!(interp_commands(0.015)[0], "cl_updaterate 67");
        assert_eq!(interp_commands(0.01)[0], "cl_updaterate 100");
    }
}
