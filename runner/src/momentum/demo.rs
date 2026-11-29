// One Momentum demo render: the demo script times it, the game-time clock records as for replays (no startmovie in Strata).

use crate::demo::net::Demo;
use crate::demo::render::{interp_commands, vdm, Action, DemoPlan};
use crate::error::{Kind, RenderError, Result};
use crate::game::encoder::capture_args;
use crate::game::install::{find_map, wait_for_no_game};
use crate::game::launch::{game_env, run_game, wait_for_capture, Launch};
use crate::game::mux::mux;
use crate::momentum::render::{
    clock_rate, copy_player_settings, settings_cfg, to_device_rate, wait_for_sound, BEEP, MARK, MARK_NOTE,
    SOUND_LATENCY,
};
use crate::overlay::data::Track;
use crate::overlay::feed::Feeds;
use crate::session::Session;
use crate::settings::{num, Settings};
use crate::Rendered;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The settings the demo script runs (cfg/, written per render).
const DEMO_CFG: &str = "srl_demo.cfg";

/// Game frames from the clock's start (on the map's load) to its key press,
/// which plays the demo: by then the loading screen is gone. Each is a whole
/// video frame long.
const PLAY_KEY_FRAME: u32 = 30;

/// The demo script: settings on the first tick (from then the game runs in
/// game time, slowed by the timescale), a skip to shortly before the start,
/// the settings again and whom to follow 40 ticks before (the recorder's own settings run in playback), and the
/// mark file on the start tick, which starts the recording in that frame.
/// The game is closed once the video and sound are complete.
fn script(plan: &DemoPlan, beeps: Option<i64>) -> String {
    let (start, end, first) = (plan.start, plan.end, plan.first_tick);
    let exec = format!("exec {}", DEMO_CFG.trim_end_matches(".cfg"));
    let preload = if beeps.is_some() { format!("; play {BEEP}") } else { String::new() };
    let mut actions = vec![(first + 1, Action::Commands(format!("{exec}{preload}")))];
    if start - 100 > first + 2 {
        actions.push((first + 2, Action::Skip(start - 100)));
    }
    let mut at_start = vec![exec];
    at_start.extend(plan.commands.iter().cloned());
    actions.extend([
        (start - 40, Action::Commands(at_start.join("; "))),
        (start, Action::Commands(format!("exec {}", MARK.trim_end_matches(".cfg")))),
    ]);
    // Sound timing tests (SRL_TEST_BEEPS=<ticks>).
    if let Some(every) = beeps {
        actions.extend((start..end).step_by(every as usize).map(|t| (t, Action::Commands(format!("play {BEEP}")))));
    }
    vdm(actions)
}

/// The render's settings for playback (cfg/srl_demo.cfg), with two ticks of
/// interpolation as every demo render (`interp_commands`). The settings' own
/// commands still come last.
fn demo_settings(settings: &Settings, timescale: f64, tick_interval: f32) -> String {
    let mut c = settings_cfg(settings, timescale);
    let at = c.len() - settings.commands.len();
    c.splice(at..at, interp_commands(tick_interval));
    c.push("hideconsole".into());
    c.join("\n") + "\n"
}

pub fn render(s: &mut Session, plan: &DemoPlan, settings: &Settings, log: &Path) -> Result<Rendered> {
    let out = &plan.out;
    let stem = out.with_extension("");
    let game_dir = s.lab.game_dir(plan.game);
    copy_player_settings(&game_dir)?;
    let io = |what: &'static str| move |e| RenderError::io(Kind::Game, what, e);
    let cfg = game_dir.join("cfg");
    // The layer waits for this file until the clock runs; nothing writes it.
    let start_file = cfg.join("srlstart.cfg");
    let clock_file = cfg.join("srlclock.cfg");
    let mark_file = cfg.join(MARK);
    let demo_cfg = cfg.join(DEMO_CFG);
    let map_cfg = cfg.join("srl_render.cfg");
    find_map(s, plan.game, &plan.map, true)?;
    s.say(plan.summary.clone());
    std::fs::create_dir_all(out.parent().unwrap_or(Path::new("."))).map_err(io("the output folder"))?;
    let copy = game_dir.join("srldemo.dem");
    std::fs::copy(&plan.input, &copy).map_err(io("copying the demo"))?;
    if !plan.blank.is_empty() {
        let mut f = std::fs::OpenOptions::new().write(true).open(&copy).map_err(io("the demo's copy"))?;
        for &at in &plan.blank {
            f.seek(SeekFrom::Start(at as u64)).and_then(|_| f.write_all(&[0])).map_err(io("the demo's copy"))?;
        }
    }
    let _ = std::fs::remove_file(&start_file);
    let _ = std::fs::remove_file(&clock_file);
    let beeps = std::env::var("SRL_TEST_BEEPS").ok().and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0);
    std::fs::write(&mark_file, MARK_NOTE).map_err(io("writing the mark config"))?;
    let (rate, timescale) = clock_rate(settings.fps, settings.blur_samples);
    std::fs::write(&demo_cfg, demo_settings(settings, timescale, plan.tick_interval))
        .map_err(io("writing the demo's config"))?;
    std::fs::write(game_dir.join("srldemo.vdm"), script(plan, beeps)).map_err(io("the demo script"))?;
    // Strata defers playdemo until the network runs in multiplayer mode,
    // which it never does at the main menu (net_start crashes it): the map
    // loads first. Played from the map's own load (game_postent.cfg), the
    // demo never got past its start: game_postent.cfg's srl_render.cfg starts
    // the clock and binds its key, which plays the demo PLAY_KEY_FRAME frames on.
    let map = "bind scrolllock \"playdemo srldemo\"\nhideconsole\nhost_writeconfig srlclock\n";
    std::fs::write(&map_cfg, map).map_err(io("writing the render config"))?;
    let (args, encoder) = capture_args(s, settings, &stem)?;
    let track = || Track::from_demo(&Demo::open(&plan.input)?, plan.start, plan.end, plan.follow_entity);
    let (feeds, args) = Feeds::start(s, settings, crate::overlay::data::one_track(track), plan.frames, &stem, args)?;
    let video = PathBuf::from(format!("{}.video.mkv", stem.display()));
    let wav = PathBuf::from(format!("{}.wav", stem.display()));
    let _ = std::fs::remove_file(&wav);
    let mut env = game_env(s, plan.game, &plan.map, settings, &args, &video, plan.frames, &clock_file);
    for (k, v) in [
        ("SRL_CAPTURE_START_FILE", start_file.display().to_string()),
        ("SRL_CLOCK_RATE", num(rate)),
        ("SRL_CLOCK_OWN_FRAMETIME", "1".into()),
        ("SRL_CLOCK_NO_DUMP", "1".into()),
        ("SRL_CLOCK_RECORD_MARK", MARK.into()),
        ("SRL_CLOCK_KEY_FRAMES", PLAY_KEY_FRAME.to_string()),
        ("SRL_CLOCK_AUDIO_OUT", wav.display().to_string()),
        ("SRL_CLOCK_AUDIO_SCALE", num(timescale)),
        ("SRL_CLOCK_AUDIO_SKIP", num(SOUND_LATENCY)),
    ] {
        env.insert(k.into(), v);
    }
    wait_for_no_game(s)?;
    let launch = Launch {
        game: plan.game,
        args: vec!["+map".into(), plan.map.clone()],
        log: Some(log),
        env: Some(env),
        size: Some((settings.width, settings.height)),
        detail: settings.detail,
        msaa: settings.antialias,
        hdr: settings.hdr,
    };
    let mut game = run_game(s, launch)?;
    let t_launch = Instant::now();
    let recorded = wait_for_capture(s, &mut game, log, true, 0.0);
    if recorded.is_ok() {
        wait_for_sound(s, &mut game, log)?;
    }
    game.close(s);
    game.finish(s);
    for f in [&start_file, &clock_file, &mark_file, &demo_cfg, &map_cfg, &copy, &game_dir.join("srldemo.vdm")] {
        let _ = std::fs::remove_file(f);
    }
    recorded?;
    s.say(format!("+{:.2}s recording finished", t_launch.elapsed().as_secs_f64()));
    if !wav.is_file() {
        return Err(RenderError::new(Kind::Game, "the game's sound wasn't recorded (see the log)"));
    }
    to_device_rate(s, &wav, timescale)?;
    mux(s, &video, &wav, out, settings.audio_delay_ms)?;
    let files = [out.clone(), wav].into_iter().chain(feeds.finish(s)?).collect();
    s.say(format!("wrote {}", out.display()));
    Ok(Rendered { files, frames: plan.frames, encoder })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_ticks_of_interpolation_before_the_settings_commands() {
        let s = Settings { commands: vec!["fov_desired 100".into()], ..Settings::default() };
        let c = demo_settings(&s, 0.25, 1.0 / 66.666_67);
        assert!(c.contains("cl_updaterate 67\ncl_interp 0\ncl_interp_ratio 2\nfov_desired 100\nhideconsole\n"), "{c}");
    }
}
