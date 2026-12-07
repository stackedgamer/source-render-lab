// One Momentum replay render: the plan from the header, then the game playing it from our folder's config.

use crate::error::{Kind, RenderError, Result};
use crate::events::{FileInfo, InputKind};
use crate::game::encoder::capture_args;
use crate::game::install::{find_install, find_map, link_map, tool, wait_for_no_game};
use crate::game::launch::{game_env, run_game, wait_for_capture, Game, Launch};
use crate::game::mux::mux;
use crate::game::profile::MOMENTUM;
use crate::game::video::{detail_command, momentum_levels};
use crate::momentum::file;
use crate::momentum::volumetrics::map_shows_volumetrics;
use crate::overlay::data::Track;
use crate::overlay::feed::Feeds;
use crate::session::Session;
use crate::settings::{num, Settings};
use crate::Rendered;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The engine never runs a frame shorter than 1 ms (it spins without drawing,
/// whatever fps_max says), so the clock steps at most this many frames a second
/// of engine time and host_timescale slows the game to the blur's sample rate.
const MAX_ENGINE_FPS: u32 = 960;

/// Game frames from the clock's start to its two key presses, each a whole
/// video frame long until the second (the replay is paused). By the first the
/// loading screen is gone and the player is in the game: it seeks to the start
/// again (a seek during loading leaves a stale view while paused). The
/// second plays the replay and starts the recording.
const KEY_FRAMES: [u32; 2] = [20, 30];

/// The config the key runs: opening it starts the recording.
/// Seconds recorded after the replay's last tick: playback stops on the
/// finish, as the player reaches the end zone, and the game then holds that
/// picture (a few frames on, inside the zone), so an edit has room to fade.
pub const END_HOLD: f64 = 3.0;

/// Weather needs the map's shape and the clock's camera, neither of which
/// Momentum gives yet (packed maps, no VClient017; docs/weather.md): its
/// renders leave it out.
pub const NO_WEATHER: &str = "Weather isn't in Momentum Mod yet: rendered without it";

pub(crate) const MARK: &str = "srlmark.cfg";

/// The mark config's note; the sound tests' beep (in the game's own files).
pub(crate) const MARK_NOTE: &str = "// Source Render Lab: the recording starts on the frame this runs\n";
pub(crate) const BEEP: &str = "buttons/blip1.wav";

/// How far ahead the game mixes sound (`snd_mixahead`, engine seconds): past
/// what its sound buffer holds, so it always mixes as far ahead as it can. A
/// sound then starts the same time after its frame whenever it plays (with
/// less, sounds in the first part of a video came later than the rest).
const SOUND_MIXAHEAD: f64 = 0.4;

/// How far ahead that is: the game's sound buffer, in engine seconds, measured
/// with test beeps. Linux (SDL): 352 ms at 24, 40 and 64 samples, within 2 ms.
/// Windows (DirectSound, 14 blocks of 512 samples): 156 ms, within 1.5 ms.
/// The clock leaves it out of the wav, so each sound starts on its frame.
pub(crate) const SOUND_LATENCY: f64 = if cfg!(windows) { 0.156 } else { 0.352 };

#[derive(Clone, Debug)]
pub struct MomPlan {
    pub input: PathBuf,
    pub out: PathBuf,
    pub header: file::MtvHeader,
    /// The replay tick the render starts on.
    pub start_tick: u64,
    pub frames: u64,
    pub seconds: f64,
    pub summary: String,
    /// Within the clip: where the replay couldn't be read, or why its frames can't be.
    pub warnings: Vec<String>,
}

impl MomPlan {
    fn start(&self) -> f64 {
        self.start_tick as f64 / self.header.tickrate as f64
    }

    pub fn info(&self) -> FileInfo {
        let h = &self.header;
        FileInfo {
            kind: InputKind::Replay,
            game: &MOMENTUM,
            map: h.map.clone(),
            tickrate: h.tickrate as f64,
            length: h.ticks as f64 / h.tickrate as f64 + END_HOLD,
            start: self.start(),
            end: self.start() + self.seconds,
            recorder: Some(h.player.clone()),
            follow: None,
        }
    }

    pub fn what(&self) -> String {
        let a = self.start();
        format!("Momentum replay on {}, {a:.2}-{:.2} s ({} frames)", self.header.map, a + self.seconds, self.frames)
    }
}

/// Checks a Momentum replay job without starting the game. start, end:
/// seconds into the replay (default: all of it and END_HOLD after); the start
/// rounds to a tick.
pub fn prepare(
    s: &mut Session,
    input: &Path,
    out: &Path,
    settings: &Settings,
    start: Option<f64>,
    end: Option<f64>,
) -> Result<MomPlan> {
    let bad = |m: &str| RenderError::new(Kind::BadJob, format!("{m} (Momentum replays, for now)"));
    if settings.hash || settings.lossless {
        return Err(bad("no hash or lossless output"));
    }
    if !settings.clock {
        return Err(bad("the game-time clock can't be turned off"));
    }
    let input = std::path::absolute(input).unwrap_or(input.to_path_buf());
    let h = file::read(&input)?;
    let length = h.ticks as f64 / h.tickrate as f64 + END_HOLD;
    let start_tick = start.map(|t| (t * h.tickrate as f64).round_ties_even() as i64).unwrap_or(0);
    if !(0..h.ticks as i64).contains(&start_tick) {
        let t = start.unwrap_or(0.0);
        return Err(RenderError::new(Kind::BadRange, format!("start {t} s is outside the replay (0-{length:.2} s)")));
    }
    let start_tick = start_tick as u64;
    let a = start.unwrap_or(0.0);
    let fps = settings.fps as u64;
    let to_end = ((h.ticks - start_tick) * fps).div_ceil(h.tickrate as u64) + (END_HOLD * fps as f64) as u64;
    let frames = match end {
        None => to_end,
        Some(e) if e > a && e <= length + 1.0 / fps as f64 + 0.005 => {
            (((e - a) * fps as f64).round_ties_even() as u64).clamp(1, to_end)
        }
        Some(e) => {
            return Err(RenderError::new(
                Kind::BadRange,
                format!("end {e} s must be after the start and within the replay (0-{length:.2} s)"),
            ))
        }
    };
    find_map(s, &MOMENTUM, &h.map, false)?;
    let seconds = frames as f64 / fps as f64;
    let rate = h.tickrate as f64;
    let read = std::fs::read(&input).map_err(|e| e.to_string()).and_then(|b| super::frames::read(&b, h.ticks));
    let mut warnings: Vec<String> = match read {
        Ok(t) => super::frames::unread_warning(&t.unread_seconds(rate), a, a + seconds).into_iter().collect(),
        Err(e) => vec![format!("This replay's frames can't be read ({e}): no speed, keys or timer")],
    };
    if settings.look.weather.any() {
        warnings.push(NO_WEATHER.into());
    }
    let from = if start_tick > 0 { format!(" from tick {start_tick}") } else { String::new() };
    let summary = format!(
        "{} by {}, {:.3} s run, {} ticks at {} tick ({:.2} s, held {END_HOLD} s after) -> {frames} frames at {fps} fps{from}",
        h.map, h.player, h.run_time, h.ticks, h.tickrate, length - END_HOLD
    );
    Ok(MomPlan {
        input,
        out: std::path::absolute(out).unwrap_or(out.to_path_buf()),
        header: h,
        start_tick,
        frames,
        seconds,
        summary,
        warnings,
    })
}

/// The clock's rate (engine frames a second) and host_timescale for a blur
/// of `samples` at `fps`: samples x fps game frames a second, within the
/// engine's 1 ms floor.
pub(crate) fn clock_rate(fps: u32, samples: u32) -> (f64, f64) {
    let n = fps * samples;
    let k = n.div_ceil(MAX_ENGINE_FPS).max(1);
    (n as f64 / k as f64, 1.0 / k as f64)
}

/// The player's own picture settings at the highest levels (`video::momentum_levels`),
/// and their Panorama storage (without it the first launch shows the legal
/// consent dialog), copied into our folder before each launch. Volumetrics
/// off where the map has none (`volumetrics.rs`): the same picture, faster.
pub(crate) fn copy_player_settings(game_dir: &Path, volumetrics: bool) -> Result<()> {
    let real = find_install(&MOMENTUM)?.join(MOMENTUM.folder);
    for f in ["cfg/video.txt", "panorama_storage.db"] {
        if real.join(f).is_file() {
            std::fs::copy(real.join(f), game_dir.join(f))
                .map_err(|e| RenderError::io(Kind::Game, "copying the game's settings", e))?;
        }
    }
    momentum_levels(&game_dir.join("cfg/video.txt"), volumetrics);
    Ok(())
}

/// The game's settings for a render: the game-time clock's needs, the
/// display settings, the sound in the game's own frames (also for demos).
pub(crate) fn settings_cfg(settings: &Settings, timescale: f64) -> Vec<String> {
    let mut c = vec![
        "echo \"[srl] render config\"".to_string(),
        "sv_cheats 1".into(),
        // A frame limit would wait forever on the game-time clock; unfocused, the game sleeps.
        "fps_max 0".into(),
        "engine_no_focus_sleep 0".into(),
        format!("host_timescale {}", num(timescale)),
        // Threaded drawing needs srl_tickrate, which Strata games don't run.
        "mat_queue_mode 0".into(),
        format!("cl_drawhud {}", settings.hud as u8),
        format!("r_drawviewmodel {}", settings.viewmodel as u8),
        detail_command(settings.detail),
        // The sound: on when the window isn't focused, at full volume, mixed
        // and loaded in the game's own frames (by default both run on real
        // time, which put sounds 9-41 ms late, varying), as far ahead as the
        // game can (SOUND_MIXAHEAD).
        "snd_mute_losefocus 0".into(),
        "volume 1".into(),
        "snd_mix_async 0".into(),
        "snd_async_fullyasync 0".into(),
        format!("snd_mixahead {}", num(SOUND_MIXAHEAD)),
    ];
    if !settings.hud {
        // Panorama draws nothing over the game then; painting it costs time.
        c.push("panorama_suspend_paint 1".into());
    }
    c.extend(settings.commands.iter().cloned());
    c
}

/// The config game_postent.cfg runs once the map has loaded, while the loading
/// screen is still up: settings, the replay paused on its first tick, then the
/// clock's start file. The key the clock presses at KEY_FRAMES seeks again,
/// then plays and runs the mark file, which starts the recording in that
/// frame (clock/srl_clock_cue.h). It plays with a seek that says play, not the
/// play/pause toggle, which pauses a replay that is somehow already playing.
fn render_cfg(settings: &Settings, timescale: f64, start_tick: u64) -> String {
    let mut c = settings_cfg(settings, timescale);
    c.push("mom_tv_replay_watch \"momtv/render.mtv\"".into());
    c.push(format!("mom_tv_replay_goto {start_tick} pause"));
    c.push(format!("alias srl_seek \"mom_tv_replay_goto {start_tick} pause; alias srl_cue srl_play\""));
    c.push(format!("alias srl_play \"mom_tv_replay_goto {start_tick} play; exec {MARK}\""));
    c.push("alias srl_cue srl_seek".into());
    c.push("bind scrolllock srl_cue".into());
    c.push("hideconsole".into());
    c.push("host_writeconfig srlclock".into());
    c.join("\n") + "\n"
}

/// The clock's wav runs at the device's rate over the timescale (game time,
/// right pitch); back to the device's rate, in place.
pub(crate) fn to_device_rate(s: &Session, wav: &Path, timescale: f64) -> Result<()> {
    let head = std::fs::read(wav).map_err(|e| RenderError::io(Kind::Audio, "reading the sound", e))?;
    let rate = head.get(24..28).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64).unwrap_or(0.0);
    let device = (rate * timescale).round();
    if device <= 0.0 || device == rate {
        return Ok(());
    }
    let tmp = wav.with_extension("resampled.wav");
    let r = crate::child::command(tool(&s.lab, "ffmpeg"))
        .args(["-v", "error", "-y", "-i"])
        .arg(wav)
        .args(["-af", &format!("aresample={device}:filter_size=64"), "-c:a", "pcm_s16le"])
        .arg(&tmp)
        .output()
        .map_err(|e| RenderError::io(Kind::Audio, "running ffmpeg", e))?;
    if !r.status.success() {
        let err = String::from_utf8_lossy(&r.stderr);
        return Err(RenderError::new(Kind::Audio, format!("resampling the sound failed: {}", err.trim())));
    }
    std::fs::rename(&tmp, wav).map_err(|e| RenderError::io(Kind::Audio, "replacing the sound", e))
}

pub fn render(s: &mut Session, plan: &MomPlan, settings: &Settings, log: &Path) -> Result<Rendered> {
    let out = &plan.out;
    let stem = out.with_extension("");
    let game_dir = s.lab.game_dir(&MOMENTUM);
    let io = |what: &'static str| move |e| RenderError::io(Kind::Game, what, e);
    let cfg = game_dir.join("cfg");
    // The layer waits for this file until the clock runs; nothing writes it.
    let start_file = cfg.join("srlstart.cfg");
    let clock_file = cfg.join("srlclock.cfg");
    let mark_file = cfg.join(MARK);
    let render_cfg_file = cfg.join("srl_render.cfg");
    std::fs::create_dir_all(game_dir.join("momtv")).map_err(io("the game folder"))?;
    std::fs::create_dir_all(out.parent().unwrap_or(Path::new("."))).map_err(io("the output folder"))?;
    std::fs::copy(&plan.input, game_dir.join("momtv").join("render.mtv")).map_err(io("copying the replay"))?;
    let map = link_map(s, &MOMENTUM, &plan.header.map)?;
    let volumetrics = map_shows_volumetrics(&map);
    copy_player_settings(&game_dir, volumetrics)?;
    let _ = std::fs::remove_file(&start_file);
    let _ = std::fs::remove_file(&clock_file);
    // Sound timing tests (SRL_TEST_BEEPS=<video frames>): a beep
    // on the recording's first frame and the clock's key pressed every that many
    // frames, bound to the beep from here on.
    let beeps = std::env::var("SRL_TEST_BEEPS").ok().and_then(|v| v.parse::<u32>().ok()).filter(|n| *n > 0);
    let mark = match beeps {
        Some(_) => format!("{MARK_NOTE}play {BEEP}\nbind scrolllock \"play {BEEP}\"\n"),
        None => MARK_NOTE.to_string(),
    };
    std::fs::write(&mark_file, mark).map_err(io("writing the mark config"))?;
    s.say(plan.summary.clone());
    let (args, encoder) = capture_args(s, settings, &stem)?;
    let track = || {
        let bytes = std::fs::read(&plan.input).map_err(|e| e.to_string())?;
        Track::from_mtv(&bytes, plan.start_tick as i64)
    };
    let (feeds, args) = Feeds::start(s, settings, crate::overlay::data::one_track(track), plan.frames, &stem, args)?;
    let (rate, timescale) = clock_rate(settings.fps, settings.blur_samples);
    let mut cfg_text = render_cfg(settings, timescale, plan.start_tick);
    if beeps.is_some() {
        // Loaded now (thrown away with the loading's sound), not on the first beep.
        cfg_text = format!("play {BEEP}\n{cfg_text}");
    }
    std::fs::write(&render_cfg_file, cfg_text).map_err(io("writing the render config"))?;
    let video = PathBuf::from(format!("{}.video.mkv", stem.display()));
    let wav = PathBuf::from(format!("{}.wav", stem.display()));
    let _ = std::fs::remove_file(&wav);
    let mut env = game_env(s, &MOMENTUM, &plan.header.map, settings, &args, &video, plan.frames, &clock_file);
    for (k, v) in [
        ("SRL_CAPTURE_START_FILE", start_file.display().to_string()),
        ("SRL_CLOCK_RATE", num(rate)),
        // No srl_tickrate: the clock sets each frame's time itself (frame skipping).
        ("SRL_CLOCK_OWN_FRAMETIME", "1".into()),
        ("SRL_CLOCK_NO_DUMP", "1".into()),
        ("SRL_CLOCK_KEY_FRAMES", KEY_FRAMES.map(|f| f.to_string()).join(",")),
        ("SRL_CLOCK_RECORD_MARK", MARK.into()),
    ] {
        env.insert(k.into(), v);
    }
    sound_env(&mut env, &wav, timescale);
    if let Some(n) = beeps {
        env.insert("SRL_CLOCK_BEEP_EVERY".into(), n.to_string());
    }
    wait_for_no_game(s)?;
    let launch = Launch {
        game: &MOMENTUM,
        // Windows: its sound through DirectSound, which the clock can take in
        // game time (clock/srl_clock_dsound_win.h), not XAudio2.
        args: [cfg!(windows).then(|| "-directsound".to_string()), Some("+map".into()), Some(plan.header.map.clone())]
            .into_iter()
            .flatten()
            .collect(),
        log: Some(log),
        env: Some(env),
        size: Some((settings.width, settings.height)),
        detail: settings.detail,
        msaa: settings.antialias,
        hdr: settings.hdr,
    };
    let mut game = run_game(s, launch)?;
    let t_launch = Instant::now();
    // The game is killed afterwards, its encoder with it: wait until that has finished.
    let recorded = wait_for_capture(s, &mut game, log, true, 0.0);
    if recorded.is_ok() {
        wait_for_sound(s, &mut game, log)?;
    }
    game.close(s);
    game.finish(s);
    let _ = std::fs::remove_file(&render_cfg_file);
    for f in [&start_file, &clock_file, &mark_file] {
        let _ = std::fs::remove_file(f);
    }
    recorded?;
    s.say(format!("+{:.2}s recording finished", t_launch.elapsed().as_secs_f64()));
    finish_sound(s, &wav, timescale)?;
    mux(s, &video, &wav, out, settings.audio_delay_ms)?;
    let files = [out.clone(), wav].into_iter().chain(feeds.finish(s)?).collect();
    s.say(format!("wrote {}", out.display()));
    Ok(Rendered { files, frames: plan.frames, encoder })
}

/// The clock's sound settings: it stands in for the game's sound device (Linux
/// its SDL device, Windows its DirectSound buffer; clock/srl_clock_audio.h).
pub(crate) fn sound_env(env: &mut std::collections::BTreeMap<String, String>, wav: &Path, timescale: f64) {
    env.insert("SRL_CLOCK_AUDIO_OUT".into(), wav.display().to_string());
    env.insert("SRL_CLOCK_AUDIO_SCALE".into(), num(timescale));
    env.insert("SRL_CLOCK_AUDIO_SKIP".into(), num(SOUND_LATENCY));
}

/// The recorded wav, resampled to the device's rate.
pub(crate) fn finish_sound(s: &mut Session, wav: &Path, timescale: f64) -> Result<()> {
    if !wav.is_file() {
        return Err(RenderError::new(Kind::Game, "the game's sound wasn't recorded (see the log)"));
    }
    to_device_rate(s, wav, timescale)
}

/// The clock leaves the game's sound latency out of the wav's start, so the
/// wav is complete a little after the video (at half speed 0.18 s of game
/// time): wait for it before the game is closed.
pub(crate) fn wait_for_sound(s: &mut Session, game: &mut Game, log: &Path) -> Result<()> {
    let t = Instant::now();
    while t.elapsed() < std::time::Duration::from_secs(10) && game.running() {
        let text = String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).into_owned();
        if text.contains("[srl_clock] sound: the wav is complete") {
            return Ok(());
        }
        s.sleep(Session::POLL)?;
    }
    s.say("the game's sound didn't reach the video's length; its end may be silent".to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_within_the_engine_floor() {
        assert_eq!(clock_rate(60, 64), (960.0, 0.25));
        assert_eq!(clock_rate(60, 1), (60.0, 1.0));
        assert_eq!(clock_rate(60, 16), (960.0, 1.0));
        assert_eq!(clock_rate(60, 32), (960.0, 0.5));
        let (r, t) = clock_rate(144, 64);
        assert!(r <= 960.0 && (r / t - 144.0 * 64.0).abs() < 1e-6, "{r} {t}");
    }

    #[test]
    fn config_plays_the_replay_last() {
        let c = render_cfg(&Settings::default(), 0.25, 300);
        assert!(c.contains("host_timescale 0.25\n"), "{c}");
        assert!(c.contains("panorama_suspend_paint 1\n"), "{c}");
        assert!(
            c.contains("snd_mute_losefocus 0\nvolume 1\nsnd_mix_async 0\nsnd_async_fullyasync 0\nsnd_mixahead 0.4\n"),
            "{c}"
        );
        assert!(
            c.ends_with(
                "mom_tv_replay_watch \"momtv/render.mtv\"\nmom_tv_replay_goto 300 pause\n\
                 alias srl_seek \"mom_tv_replay_goto 300 pause; alias srl_cue srl_play\"\n\
                 alias srl_play \"mom_tv_replay_goto 300 play; exec srlmark.cfg\"\n\
                 alias srl_cue srl_seek\nbind scrolllock srl_cue\n\
                 hideconsole\nhost_writeconfig srlclock\n"
            ),
            "{c}"
        );
    }
}
