// The live viewfinder (docs/editor-camera.md): the game kept open on a queue item's clip, paused where the app's playhead is, its camera flown, set from the app, or playing the shots back.

mod clip;
mod clock;
mod look;
mod open;
mod trails;
pub use open::WINDOW;

use crate::camera::speed::Timeline;
use crate::camera::{change_hold, key_from_view, Camera, CameraKey, Hold, Speed};
use crate::error::{Kind, RenderError, Result};
use crate::game::launch::Game;
use crate::game::rcon;
use crate::session::{Lab, Session};
use crate::Plan;
pub use clip::RunnerStart;
use clip::{prepare, write_files, Clip};
pub use clock::GameKey;
use clock::{mono_now, Clock, Frame, Heard};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What the app asks of the open game. Times are the clip's own (seconds from its start, game time).
#[derive(Clone, Debug)]
pub enum Command {
    /// Go to moment `at` and stay there, the shots shown `into` seconds into a freeze there.
    Seek {
        at: f64,
        into: f64,
    },
    /// The recording's own view.
    Own,
    /// The camera at x y z pitch yaw roll fov in the map.
    Pose([f64; 7]),
    /// The shots as they render, at the paused moment `at`, `into` seconds into a freeze there.
    Shots {
        camera: Camera,
        speed: Speed,
        at: f64,
        into: f64,
    },
    /// Plays `from` (`into` seconds into a freeze there)..`to` with the shots and slow motion on real
    /// time, then back to `back`.
    Preview {
        camera: Camera,
        speed: Speed,
        from: f64,
        into: f64,
        to: f64,
        back: f64,
    },
    StopPreview,
    /// A free key from the camera as now drawn, at the clip's time `at`.
    MakeKey {
        hold: Hold,
        at: f64,
        /// The runner it follows (a race; by place in the job's `replays`, 0 the first).
        runner: usize,
    },
    /// A free key as another kind, showing the same at its moment.
    ChangeHold {
        key: CameraKey,
        hold: Hold,
    },
    /// The note in the game's corner, a line each (at most 8; none: nothing drawn).
    Note(Vec<String>),
    /// Test input for flying, as if from the game window: `input TYPE A B` (clock/srl_clock_fly.h).
    Input(u32, i32, i32),
    /// The followed player's model and (replays) weapon, as the settings
    /// `player_model` and `weapon` ("": as recorded, the knife).
    Wear {
        player_model: String,
        weapon: String,
    },
    /// The look effects' settings (depth of field, haze, light shafts, bounced light, ambient occlusion): the game shows them at once.
    Look(crate::settings::Look),
    /// A race's runners lined up again (the job's order, the followed first: a lane dragged, or the race's start
    /// changed), shown at the paused moment.
    LineUp(Vec<RunnerStart>),
    /// Path trails and name tags as the settings `trails` and `overlays.tags` (replays), and a race's runners'
    /// names and colours (the job's order; empty: as the job had them): drawn at once.
    Trails {
        trails: Option<crate::trails::Trails>,
        tags: Option<crate::overlay::Style>,
        runners: Vec<(String, [u8; 3])>,
    },
}

/// What the open game tells the app.
#[derive(Clone, Debug)]
pub enum Event {
    /// A line about getting the game ready.
    Say(String),
    /// Ready: the clip's length (seconds of game time).
    Ready {
        map: String,
        length: f64,
        /// Ticks a second (a tick is the smallest step).
        tickrate: f64,
    },
    /// What the game shows now (a few times a second).
    View(View),
    /// K pressed in the game window.
    KeyPressed,
    /// Another of the viewfinder's keys pressed in the game window, Shift held or not.
    Pressed(GameKey, bool),
    /// The key MakeKey asked for.
    Key(CameraKey),
    /// The key ChangeHold asked for (its time the same).
    KeyChanged(CameraKey),
    PreviewEnded,
    /// The game is closed (Some: why, when it went wrong).
    Ended(Option<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    /// The clip's time the game shows, and seconds into a freeze there.
    pub at: f64,
    pub into: f64,
    pub previewing: bool,
    /// Flown from the game window right now.
    pub flying: bool,
    /// The game holds a camera of its own that R or F in its window set.
    pub taken: bool,
    /// The camera drawn: x y z pitch yaw roll fov.
    pub cam: [f64; 7],
    /// Where the followed player's feet are drawn.
    pub feet: [f64; 3],
    pub fps: f64,
}

/// The game, open on its own thread.
pub struct Live {
    cmds: Sender<Command>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Live {
    pub fn send(&self, c: Command) {
        let _ = self.cmds.send(c);
    }

    /// Closes the game (rcon quit, or a signal for a demo) and waits for it.
    pub fn close(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Opens the game on the first job of `job_file` (as the app writes it for a render), its window at `place`
/// (Windows); events go to `on_event` on the game's thread.
pub fn start(lab: Lab, job_file: PathBuf, place: open::Place, on_event: impl FnMut(Event) + Send + 'static) -> Live {
    let (cmds, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        let sink = Arc::new(Mutex::new(on_event));
        let say = sink.clone();
        let mut s = Session::new(lab, &flag, move |e| {
            if let crate::events::Event::Say(m) = e {
                (say.lock().unwrap())(Event::Say(m));
            }
        });
        let emit = |e: Event| (sink.lock().unwrap())(e);
        let r = run(&mut s, &job_file, place, &rx, &emit);
        let why = r.err().filter(|e| !s.stopped() || e.kind != Kind::Stopped).map(|e| e.to_string());
        emit(Event::Ended(why));
    });
    Live { cmds, stop, thread: Some(thread) }
}

fn run(
    s: &mut Session,
    job_file: &Path,
    place: open::Place,
    rx: &Receiver<Command>,
    emit: &dyn Fn(Event),
) -> Result<()> {
    let clip = prepare(s, job_file)?;
    let mut clock = Clock::new().map_err(|e| RenderError::io(Kind::Game, "the viewfinder's port", e))?;
    let log = s.lab.out_dir().join("live.log");
    let _ = std::fs::create_dir_all(s.lab.out_dir());
    s.say("starting the game");
    let mut game = match &clip.plan {
        Plan::Replay(p) => open::replay(s, p, &clip.settings, &clock, &log, place)?,
        Plan::Demo(p) => open::demo(s, p, &clip.settings, &clock, &log, place)?,
        Plan::Momentum(_) => unreachable!("refused in prepare"),
    };
    let r = live(s, &clip, &mut game, &mut clock, rx, emit);
    s.say("closing the game");
    match &clip.plan {
        Plan::Demo(_) => game.terminate(),
        _ => {
            // The map ended before the quit: a quit with the map still up once crashed the game
            // on its way out (SourceMod touching entities the server had freed, an error box).
            clock.send("cmd disconnect; quit");
            if !game.wait_exit(Duration::from_secs(10)) {
                game.close(s);
            }
        }
    }
    game.finish(s);
    r
}

/// A preview playing: where it started (video time, and when), its end, where to go back to, the timeline.
struct Preview {
    v0: f64,
    started: f64,
    until: f64,
    back: f64,
    timeline: crate::camera::speed::Timeline,
}

struct State {
    at: f64,
    /// A demo seek's target tick, until the game is there (then its settings go again).
    seeking: Option<i64>,
    /// The shots shown while paused: the camera file and the clip's timeline.
    shots: Option<(PathBuf, crate::camera::speed::Timeline)>,
    /// Seconds into the freeze at `at` the shots are shown at.
    into: f64,
    preview: Option<Preview>,
    last: Option<Frame>,
    /// R or F took the camera: the clock says it in one frame, held here until a View carries it.
    taken: bool,
    frames: u32,
    counted: Instant,
    fps: f64,
    told: Instant,
    /// The trails and name tags the game draws.
    shown: trails::Shown,
}

fn live(
    s: &mut Session,
    clip: &Clip,
    game: &mut Game,
    clock: &mut Clock,
    rx: &Receiver<Command>,
    emit: &dyn Fn(Event),
) -> Result<()> {
    s.say("waiting for the game to draw");
    open::wait_for_clock(s, game, clock, Duration::from_secs(240))?;
    clock.send("hello");
    clock.send(&format!("entity {}", clip.entity));
    let files = s.lab.out_dir().join("live");
    std::fs::create_dir_all(&files).map_err(|e| RenderError::io(Kind::Output, "the live folder", e))?;
    let mut st = State {
        at: 0.0,
        seeking: None,
        shots: None,
        into: 0.0,
        preview: None,
        last: None,
        taken: false,
        frames: 0,
        counted: Instant::now(),
        fps: 0.0,
        told: Instant::now(),
        shown: trails::Shown::of(clip),
    };
    seek(s, clip, clock, &mut st, 0.0)?;
    send_trails(s, clip, clock, &mut st, None)?;
    if let Some(p) = clip.demo() {
        // Until the demo sits on the clip's start (a long demo takes a while the first time).
        let end = Instant::now() + Duration::from_secs(120);
        while st.seeking.is_some() && Instant::now() < end {
            heard(s, clip, clock, &mut st, emit)?;
            s.sleep(Duration::from_millis(20))?;
        }
        s.say(format!("the demo is on tick {}", p.start));
    }
    emit(Event::Ready { map: clip.track_map(), length: clip.length, tickrate: clip.rate() });
    let opened = Instant::now();
    slow_log(s, &format!("--- the viewfinder opened on {}", clip.track_map()));
    while game.running() {
        s.check_stop()?;
        // Scrubbing sends many seeks: only the newest counts.
        let mut cmds: Vec<Command> = rx.try_iter().collect();
        // So does dragging a runner's lane: only the newest line-up. And dragging a shot or a freeze
        // sends the whole path at every step (each a few MB written and read back by the game): only
        // the newest, or a drag queues up a minute of them ahead of Play and Stop.
        let kinds: [fn(&Command) -> bool; 3] = [
            |c| matches!(c, Command::Seek { .. }),
            |c| matches!(c, Command::LineUp(_)),
            |c| matches!(c, Command::Shots { .. }),
        ];
        for newest in kinds {
            if let Some(last) = cmds.iter().rposition(newest) {
                let mut i = 0;
                cmds.retain(|c| {
                    i += 1;
                    !newest(c) || i - 1 == last
                });
            }
        }
        let (n, batch) = (cmds.len(), Instant::now());
        for c in cmds {
            let (what, t0) = (brief(&c), Instant::now());
            command(s, clip, clock, &mut st, &files, c, emit)?;
            slow_note(s, &what, t0.elapsed(), opened.elapsed());
        }
        if n > 1 {
            slow_note(s, &format!("{n} commands in a row"), batch.elapsed(), opened.elapsed());
        }
        heard(s, clip, clock, &mut st, emit)?;
        std::thread::sleep(Duration::from_millis(4));
    }
    Err(RenderError::new(Kind::Game, "the game was closed"))
}

/// A command in a few words for the slow-command log: its kind and times, not its shots.
fn brief(c: &Command) -> String {
    match c {
        Command::Seek { at, into } => format!("seek {at:.3} ({into:.2} into a freeze)"),
        Command::Shots { at, into, .. } => format!("shots at {at:.3} ({into:.2} into a freeze)"),
        Command::Preview { from, into, to, back, .. } => {
            format!("preview {from:.3} ({into:.2} into a freeze) to {to:.3}, back to {back:.3}")
        }
        other => format!("{other:?}").chars().take_while(|c| c.is_alphanumeric()).collect(),
    }
}

/// Commands that held the viewfinder for over a second (the app's Stop waits behind them), kept across
/// sessions in out/live-slow.log: the game's own log is rewritten each time it opens.
fn slow_note(s: &mut Session, what: &str, took: Duration, since_open: Duration) {
    if took >= Duration::from_secs(1) {
        slow_log(s, &format!("{:.1} s in: {what} took {:.1} s", since_open.as_secs_f64(), took.as_secs_f64()));
    }
}

fn slow_log(s: &mut Session, line: &str) {
    s.say(line);
    use std::io::Write;
    let path = s.lab.out_dir().join("live-slow.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

fn seek(s: &mut Session, clip: &Clip, clock: &mut Clock, st: &mut State, t: f64) -> Result<()> {
    let t = t.clamp(0.0, clip.length);
    st.at = t;
    let tick = clip.tick(t);
    match clip.plan {
        Plan::Replay(_) => {
            rcon(s, &[&format!("srl_replay_prepare {tick}")])?;
            // The paused moment for the layer's trails and tags: the tick the bot is put on.
            clock.send(&format!("moment {:.6}", (tick - clip.tick(0.0)) as f64 / clip.rate()));
        }
        _ => {
            clock.send(&format!("cmd demo_gototick {tick} 0 1"));
            st.seeking = Some(tick);
        }
    }
    show_shots(clock, st);
    Ok(())
}

/// Another model or weapon for the followed player, shown at once: the model
/// swapped by the clock; the weapon given by the replay plugin as it does on
/// every seek (in a preview, on the seek back after it).
fn wear(s: &mut Session, clip: &Clip, clock: &mut Clock, st: &mut State, model: &str, weapon: &str) -> Result<()> {
    let path = crate::camera::player_model(model).map_err(|e| RenderError::new(Kind::BadJob, e))?;
    clock.send(&format!("model {path}"));
    if let Plan::Replay(_) = clip.plan {
        if !weapon.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(RenderError::new(Kind::BadJob, format!("no weapon \"{weapon}\"")));
        }
        rcon(s, &[&format!("srl_replay_weapon \"{weapon}\"")])?;
        if st.preview.is_none() {
            seek(s, clip, clock, st, st.at)?;
        }
    }
    Ok(())
}

/// A race: whose own view the game shows when, for these shots (the plugin's observer target,
/// `camera::path::observed`); taken in on the next seek or as it plays.
fn observe(s: &mut Session, clip: &Clip, camera: &Camera, speed: &Speed) -> Result<()> {
    let Plan::Replay(p) = &clip.plan else { return Ok(()) };
    if p.race.is_empty() {
        return Ok(());
    }
    let timeline = speed.timeline(clip.length);
    let camera = camera.with_freezes(speed);
    let list = crate::camera::whom::observed(&camera, &timeline, timeline.video_at(clip.length));
    let ticks: Vec<String> =
        list.iter().map(|&(g, k)| format!("{:.3} {}", p.start_frame as f64 + g * p.tickrate as f64, k + 1)).collect();
    rcon(s, &[&format!("srl_replay_observe {}", ticks.join(" "))])?;
    Ok(())
}

/// The trails file for what the game shows (`timeline`: a preview's; else the shots' slow motion, if any).
fn send_trails(
    s: &mut Session,
    clip: &Clip,
    clock: &mut Clock,
    st: &mut State,
    timeline: Option<&Timeline>,
) -> Result<()> {
    let own;
    let timeline = match (timeline, &st.shots) {
        (Some(t), _) | (None, Some((_, t))) => t,
        (None, None) => {
            own = Speed::default().timeline(clip.length);
            &own
        }
    };
    st.shown.send(s, clip, clock, timeline)
}

/// The shots held at the paused moment, if they are what is shown.
fn show_shots(clock: &mut Clock, st: &State) {
    if let Some((file, timeline)) = &st.shots {
        clock.send_seq("at", &format!("{} {:.4}", clock::wire_path(file), timeline.video_at(st.at) + st.into));
    }
}

fn command(
    s: &mut Session,
    clip: &Clip,
    clock: &mut Clock,
    st: &mut State,
    files: &Path,
    c: Command,
    emit: &dyn Fn(Event),
) -> Result<()> {
    if let Command::Input(kind, a, b) = c {
        clock.send(&format!("input {kind} {a} {b}"));
        return Ok(());
    }
    if let Command::Wear { player_model, weapon } = &c {
        return wear(s, clip, clock, st, player_model, weapon);
    }
    if let Command::Look(l) = &c {
        let game = match &clip.plan {
            crate::Plan::Demo(p) => p.game,
            _ => &crate::game::profile::CSS,
        };
        return look::write(s, game, &clip.track_map(), l);
    }
    if let Command::Trails { trails, tags, runners } = c {
        (st.shown.trails, st.shown.tags, st.shown.runners) = (trails, tags, runners);
        return send_trails(s, clip, clock, st, None);
    }
    if let Command::LineUp(race) = &c {
        if let Some(line_up) = clip.line_up(race) {
            rcon(s, &line_up.iter().map(String::as_str).collect::<Vec<_>>())?;
            send_trails(s, clip, clock, st, None)?;
            if st.preview.is_none() {
                seek(s, clip, clock, st, st.at)?;
            }
        }
        return Ok(());
    }
    if let Command::Note(lines) = &c {
        for i in 0..8 {
            clock.send(&format!("note {i} {}", lines.get(i).map(|l| l.replace('\n', " ")).unwrap_or_default()));
        }
        return Ok(());
    }
    if st.preview.is_some() && !matches!(c, Command::MakeKey { .. } | Command::ChangeHold { .. }) {
        end_preview(s, clip, clock, st, emit)?;
        if matches!(c, Command::StopPreview) {
            return Ok(());
        }
    }
    match c {
        Command::Seek { at, into } => {
            st.into = into;
            // Only further into a freeze (scrubbing through it): the game stays on its moment.
            if (at - st.at).abs() < 1e-9 && st.seeking.is_none() {
                show_shots(clock, st);
            } else {
                seek(s, clip, clock, st, at)?;
            }
        }
        Command::Own => {
            st.shots = None;
            clock.send_seq("own", "");
        }
        Command::Pose(p) => {
            st.shots = None;
            let p: Vec<String> = p.iter().map(|v| format!("{v:.3}")).collect();
            clock.send_seq("pose", &p.join(" "));
        }
        Command::Shots { camera, speed, at, into } => {
            observe(s, clip, &camera, &speed)?;
            let (cam, _, timeline) = write_files(clip, files, &camera, &speed)?;
            st.shots = Some((cam, timeline));
            st.into = into;
            if (at - st.at).abs() > 1e-6 {
                seek(s, clip, clock, st, at)?;
            } else {
                show_shots(clock, st);
            }
        }
        Command::Preview { camera, speed, from, into, to, back } => {
            observe(s, clip, &camera, &speed)?;
            seek(s, clip, clock, st, from)?;
            let end = Instant::now() + Duration::from_secs(30);
            while st.seeking.is_some() && Instant::now() < end {
                heard(s, clip, clock, st, emit)?;
                s.sleep(Duration::from_millis(10))?;
            }
            let (cam, spd, timeline) = write_files(clip, files, &camera, &speed)?;
            // The trails' game time from the preview's video time: its slow motion.
            send_trails(s, clip, clock, st, Some(&timeline))?;
            // At a freeze's moment video_at is its start: on from the playhead's place in it.
            let v0 = timeline.video_at(from.clamp(0.0, clip.length)) + into.max(0.0);
            match clip.plan {
                Plan::Replay(_) => {
                    rcon(s, &[&format!("srl_replay_start {}", clip.tick(from))])?;
                }
                _ => {
                    clock.send("cmd demo_resume");
                }
            }
            clock.send_seq("play", &format!("{} {} {v0:.4}", clock::wire_path(&cam), clock::wire_path(&spd)));
            let until = timeline.video_at(to.clamp(from, clip.length));
            st.preview = Some(Preview { v0, started: mono_now(), until, back, timeline });
        }
        Command::StopPreview
        | Command::Note(_)
        | Command::Input(..)
        | Command::Wear { .. }
        | Command::Look(_)
        | Command::LineUp(_)
        | Command::Trails { .. } => {}
        Command::MakeKey { hold, at, runner } => {
            if let Some(f) = st.last {
                let [x, y, z, pitch, yaw, roll, fov] = f.cam;
                // The clock reports the first runner's drawn feet; the others' (held there) from their ticks.
                let feet = if runner == 0 { f.feet } else { clip.feet(runner, at)? };
                let key = key_from_view(&clip.follow(runner)?, at, hold, [x, y, z], [pitch, yaw], roll, fov, feet);
                emit(Event::Key(CameraKey { follow: (runner > 0).then_some(runner), ..key }));
            }
        }
        Command::ChangeHold { key, hold } => {
            let changed = change_hold(&clip.follow(key.runner())?, &key, hold);
            emit(Event::KeyChanged(CameraKey { follow: key.follow, ..changed }))
        }
    }
    Ok(())
}

/// The preview over: paused again where the app's playhead was, the shots shown.
fn end_preview(s: &mut Session, clip: &Clip, clock: &mut Clock, st: &mut State, emit: &dyn Fn(Event)) -> Result<()> {
    let Some(p) = st.preview.take() else { return Ok(()) };
    if clip.demo().is_some() {
        clock.send("cmd demo_pause");
    }
    st.shots = st.shots.take().map(|(f, _)| (f, p.timeline));
    // Out of the preview's speed before the seek: in a freeze the game runs at 0.0001 and would answer the
    // seek's rcon seconds later. The shots held, else the camera held where it is.
    if st.shots.is_some() {
        show_shots(clock, st);
    } else if let Some(f) = st.last {
        let c: Vec<String> = f.cam.iter().map(|v| format!("{v:.3}")).collect();
        clock.send_seq("pose", &c.join(" "));
    }
    seek(s, clip, clock, st, p.back)?;
    emit(Event::PreviewEnded);
    Ok(())
}

/// What the clock said since the last look: the newest frame, K, the preview's end; a View now and then.
fn heard(s: &mut Session, clip: &Clip, clock: &mut Clock, st: &mut State, emit: &dyn Fn(Event)) -> Result<()> {
    for h in clock.heard() {
        match h {
            Heard::Frame(f) => {
                st.frames += 1;
                if let (Some(target), Some(p)) = (st.seeking, clip.demo()) {
                    if (f.tick - target).abs() <= 2 {
                        st.seeking = None;
                        clock.send(&format!("cmd {}", open::demo_settings(p, &clip.settings)));
                    }
                }
                st.taken |= f.taken;
                // Flown from the game window (or R, F): it shows its own camera now, so a step mustn't put the shots back.
                if f.flying || f.taken {
                    st.shots = None;
                }
                st.last = Some(f);
            }
            Heard::Key => emit(Event::KeyPressed),
            Heard::Press(k, shift) => emit(Event::Pressed(k, shift)),
            Heard::Done(_) => {}
        }
    }
    let now = mono_now();
    let ended = st.preview.as_ref().is_some_and(|p| p.v0 + (now - p.started) >= p.until);
    if ended {
        end_preview(s, clip, clock, st, emit)?;
    }
    if st.counted.elapsed() >= Duration::from_secs(1) {
        st.fps = st.frames as f64 / st.counted.elapsed().as_secs_f64();
        (st.frames, st.counted) = (0, Instant::now());
    }
    if st.told.elapsed() >= Duration::from_millis(33) {
        st.told = Instant::now();
        if let Some(f) = st.last {
            // In a preview: the clip's time of that frame (its camera was set at f.mono), in a freeze how far into it.
            let (at, into) = match &st.preview {
                Some(p) => {
                    let v = p.v0 + (f.mono - p.started).max(0.0);
                    let at = p.timeline.game_at(v);
                    (at, if p.timeline.frozen(v) { v - p.timeline.video_at(at) } else { 0.0 })
                }
                None => (st.at, st.into),
            };
            let previewing = st.preview.is_some();
            emit(Event::View(View {
                at,
                into,
                previewing,
                flying: f.flying,
                taken: std::mem::take(&mut st.taken),
                cam: f.cam,
                feet: f.feet,
                fps: st.fps,
            }));
        }
    }
    Ok(())
}
