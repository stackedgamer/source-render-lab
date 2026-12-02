// The Camera page's live viewfinder : the game open on the page's queue item, following the playhead, showing the shots, flown from its window, keys set from it, previews played in it.

use super::free;
use super::shots::Kind;
use super::{change, push, CameraOf, Sel, PAGE};
use crate::queue::APP;
use crate::AppWindow;
use slint::{ComponentHandle, Weak};
use srl_runner::camera::{Camera, CameraKey, Hold, Speed};
use srl_runner::live::RunnerStart;
use std::cell::RefCell;

/// What the game shows: the shots as they render, a camera of its own (flown or left where it was), or the recording's view.
#[derive(Clone, Copy, PartialEq)]
enum Show {
    Shots,
    Free,
    Own,
}

struct Open {
    live: srl_runner::live::Live,
    ready: bool,
    show: Show,
    previewing: bool,
    /// Where the playhead was when the preview started, and how far into a freeze there (it follows the
    /// preview, then goes back).
    back: (f64, f64),
    fps: f64,
    /// The camera last drawn (x y z pitch yaw roll fov).
    cam: [f64; 7],
    /// Ticks a second of the run (from the game when ready).
    tickrate: f64,
    /// The note last sent to the game's corner.
    note: Vec<String>,
    /// The followed player's model and weapon the game has (`runner::worn`).
    worn: (String, &'static str),
    /// The look effects the game shows (`runner::look_of`).
    look: srl_runner::settings::Look,
    /// The trails and name tags it draws (`runner::trails_of`).
    trails: crate::runner::TrailsOf,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// New keys' kind: 0 rides with the player, 1 tripod, 2 still.
    static HOLD: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// The arrows' step, an index into STEPS.
    static STEP: std::cell::Cell<usize> = const { std::cell::Cell::new(3) };
}

/// The arrows' step sizes in ticks (↑ ↓ in the game, − + in the panel); Shift steps ten times as far.
const STEPS: [u32; 10] = [1, 2, 5, 10, 25, 50, 100, 250, 500, 1000];

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    let on = |f: fn(&AppWindow)| {
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                f(&ui);
            }
        }
    };
    ui.camera().on_open_game(on(open_game));
    ui.camera().on_close_game(on(close_game));
    ui.camera().on_set_key(on(set_key));
    ui.camera().on_preview(on(preview));
    ui.camera().on_stop_preview(on(|ui| send(ui, Cmd::StopPreview)));
    let w = weak.clone();
    ui.camera().on_set_view(move |v| {
        if let Some(ui) = w.upgrade() {
            set_view(&ui, [Show::Shots, Show::Free, Show::Own][v.clamp(0, 2) as usize]);
        }
    });
    let w = weak.clone();
    ui.camera().on_step_size(move |d| {
        if let Some(ui) = w.upgrade() {
            step_size(&ui, d);
        }
    });
    let w = weak.clone();
    ui.camera().on_change_hold(move |h| {
        if let Some(ui) = w.upgrade() {
            change_hold(&ui, h);
        }
    });
    let w = weak;
    ui.camera().on_set_hold(move |h| {
        if let Some(ui) = w.upgrade() {
            HOLD.set(h.clamp(0, 2));
            ui.camera().set_new_hold(HOLD.get());
        }
    });
}

type Cmd = srl_runner::live::Command;

/// The page's keys now (whom they follow as the job's places), the playhead, the run's length, and how far
/// into a freeze at the playhead.
fn keys() -> Option<(Camera, Speed, f64, f64, f64)> {
    PAGE.with(|p| {
        let p = p.borrow();
        let p = p.as_ref()?;
        let (at, into) = p.at();
        let camera = with_item(p.item, |it| it.job_camera(&p.camera()))?;
        Some((camera, super::slow::speed(&p.sections), at, p.run, into))
    })
}

/// The page's queue item, if it is still there.
fn with_item<T>(id: u64, f: impl FnOnce(&crate::queue::Item) -> T) -> Option<T> {
    APP.with(|a| a.borrow().items.iter().find(|it| it.id == id).map(f))
}

/// A race: whom a key made at the playhead follows, as the job's place: the shot under it, or the one before.
fn runner_here() -> usize {
    PAGE.with(|p| {
        let p = p.borrow();
        let p = p.as_ref()?;
        let shot = p.shots.iter().rev().find(|s| s.from <= p.head + 1e-6)?;
        with_item(p.item, |it| it.job_place(shot.a.follow)).flatten()
    })
    .unwrap_or(0)
}

/// A key from the game, whom it follows back as the race list's place.
fn listed(key: CameraKey) -> CameraKey {
    let item = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item));
    let follow = item.and_then(|id| with_item(id, |it| it.list_place(key.follow)).flatten());
    CameraKey { follow, ..key }
}

/// Where the game window goes, in screen pixels: right of the app if it fits on its screen, else left of it,
/// else the screen's top right corner (over the app's edge, not its middle as Windows' centring put it).
fn game_place(ui: &AppWindow) -> Option<(i32, i32)> {
    use slint::winit_030::WinitWindowAccessor;
    let (gw, gh) = (srl_runner::live::WINDOW.0 as i32, srl_runner::live::WINDOW.1 as i32);
    ui.window()
        .with_winit_window(|w| {
            let monitor = w.current_monitor()?;
            let (screen, origin) = (monitor.size(), monitor.position());
            let (at, size) = (w.outer_position().ok()?, w.outer_size());
            let (left, right) = (origin.x, origin.x + screen.width as i32);
            let y = at.y.clamp(origin.y, (origin.y + screen.height as i32 - gh).max(origin.y));
            let after = at.x + size.width as i32;
            Some(if after + gw <= right {
                (after, y)
            } else if at.x - gw >= left {
                (at.x - gw, y)
            } else {
                ((right - gw).max(left), origin.y)
            })
        })
        .flatten()
}

/// Opens the game on the page's queue item (one game at a time: not while the queue renders).
fn open_game(ui: &AppWindow) {
    if OPEN.with(|o| o.borrow().is_some()) {
        return;
    }
    {
        if APP.with(|a| a.borrow().render.is_some()) {
            crate::toast::toast_for(ui, "The queue is rendering: the game opens when it's done", 5000);
            return;
        }
        let Some(item) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item)) else { return };
        let batch = APP.with(|a| {
            let a = a.borrow();
            a.items
                .iter()
                .enumerate()
                .find(|(_, it)| it.id == item)
                .map(|(i, it)| vec![(i, it.clone(), crate::settings::effective(&a.defaults, &it.over, it.mask))])
        });
        let Some(batch) = batch else { return };
        let worn = crate::runner::worn(&batch[0].1, &batch[0].2);
        let look = crate::runner::look_of(&batch[0].2);
        let trails = crate::runner::trails_of(&batch[0].1, &batch[0].2);
        let mut job = crate::runner::job_json(&batch, false);
        // Tests see the game window through the layer's pictures (the game gets only its job's variables).
        if std::env::var_os("SRL_APP_TEST").is_some() {
            for k in ["SRL_CAPTURE_VIEWFINDER_SNAP", "SRL_CAPTURE_VIEWFINDER_SNAP_EVERY"] {
                if let Ok(v) = std::env::var(k) {
                    job["jobs"][0]["env"][k] = v.into();
                }
            }
        }
        let file = crate::out_dir().join("live-job.json");
        let _ = std::fs::create_dir_all(crate::out_dir());
        if let Err(e) = std::fs::write(&file, serde_json::to_vec_pretty(&job).unwrap_or_default()) {
            crate::toast::toast_for(ui, &format!("Can't write the game's job: {e}"), 5000);
            return;
        }
        let weak = ui.as_weak();
        let place = game_place(ui);
        let live = srl_runner::live::start(srl_runner::session::Lab::new(&crate::lab_dir()), file, place, move |e| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || event(&weak, e));
        });
        OPEN.with(|o| {
            *o.borrow_mut() = Some(Open {
                live,
                ready: false,
                show: Show::Shots,
                previewing: false,
                back: (0.0, 0.0),
                fps: 0.0,
                cam: [0.0; 7],
                tickrate: 0.0,
                note: vec![],
                worn,
                look,
                trails,
            })
        });
        let s = ui.camera();
        s.set_live(true);
        s.set_live_ready(false);
        s.set_view_mode(0);
        s.set_new_hold(HOLD.get());
        // The panel's heading already says the game is starting: the note is only the step it's on.
        s.set_live_note("".into());
    }
}

/// A step's length in seconds with the game open (one tick, or the step, Shift ten of them); None before.
pub(super) fn step_seconds(shift: bool, one_tick: bool) -> Option<f64> {
    let rate = OPEN.with(|o| o.borrow().as_ref().map(|o| o.tickrate)).filter(|r| *r > 0.0)?;
    let ticks = if one_tick { 1 } else { STEPS[STEP.get()] * if shift { 10 } else { 1 } };
    Some(ticks as f64 / rate)
}

/// A bigger (1) or smaller (-1) step.
fn step_size(ui: &AppWindow, d: i32) {
    STEP.set((STEP.get() as i32 + d.signum()).clamp(0, STEPS.len() as i32 - 1) as usize);
    show_step(ui);
}

fn show_step(ui: &AppWindow) {
    let rate = OPEN.with(|o| o.borrow().as_ref().map(|o| o.tickrate)).unwrap_or(0.0);
    ui.camera().set_step_note(step_text(STEPS[STEP.get()], rate).into());
}

/// "10 ticks · 0.10 s".
fn step_text(ticks: u32, rate: f64) -> String {
    let n = if ticks == 1 { "1 tick".to_string() } else { format!("{ticks} ticks") };
    if rate > 0.0 {
        format!("{n} · {:.2} s", ticks as f64 / rate)
    } else {
        n
    }
}

/// The note in the game's top left corner: where it is, what it shows, the keys there.
fn note_lines((at, into): (f64, f64), rate: f64, previewing: bool, flying: bool, show: Show, own: &str) -> Vec<String> {
    let tick = (at * rate).round() as i64;
    let frozen = if into > 0.0 { format!(" · frozen {into:.2} s") } else { String::new() };
    let where_ = if flying {
        format!("Flying · {} · tick {tick}{frozen}", super::show::secs(at))
    } else if previewing {
        format!("Playing · {} · tick {tick} · Esc stops", super::show::secs(at))
    } else {
        format!("{} · tick {tick}{frozen} · step {}", super::show::secs(at), step_text(STEPS[STEP.get()], rate))
    };
    let showing = match show {
        Show::Shots => "Showing the shots (as the video)",
        Show::Free => "Showing its own camera: fly it, then K",
        Show::Own => own,
    };
    vec![
        where_,
        showing.to_string(),
        String::new(),
        "<- ->  step    , .  one tick    Up Down  step size".into(),
        "Right mouse  fly    R  level    F  aim at player".into(),
        "K  key    Space  preview    Tab  view    H  hide".into(),
    ]
}

/// The note sent again when it changed.
fn send_note(previewing: bool, flying: bool, at: (f64, f64), own: &str) {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut().filter(|o| o.ready) else { return };
        let lines = note_lines(at, o.tickrate, previewing, flying, o.show, own);
        if lines != o.note {
            o.live.send(Cmd::Note(lines.clone()));
            o.note = lines;
        }
    });
}

/// A key from the game window (not flying): the playhead, the step, preview, what it shows.
fn pressed(ui: &AppWindow, k: srl_runner::live::GameKey, shift: bool) {
    use srl_runner::live::GameKey as G;
    let at = PAGE.with(|p| p.borrow().as_ref().map(|p| p.head)).unwrap_or(0.0);
    let previewing = OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.previewing));
    match k {
        G::Left | G::Right | G::TickBack | G::TickOn if !previewing => {
            let dir = if matches!(k, G::Left | G::TickBack) { -1.0 } else { 1.0 };
            if let Some(d) = step_seconds(shift, matches!(k, G::TickBack | G::TickOn)) {
                super::move_playhead(ui, at + dir * d);
            }
        }
        G::Up => step_size(ui, 1),
        G::Down => step_size(ui, -1),
        G::Space => preview(ui),
        G::Esc if previewing => send(ui, Cmd::StopPreview),
        G::Tab => {
            let next = match OPEN.with(|o| o.borrow().as_ref().map(|o| o.show)) {
                Some(Show::Shots) => Show::Free,
                Some(Show::Free) => Show::Own,
                _ => Show::Shots,
            };
            set_view(ui, next);
        }
        _ => {}
    }
}

/// Closes the game, if it is open (the page closing, a render starting).
pub(super) fn close_game(ui: &AppWindow) {
    let open = OPEN.with(|o| o.borrow_mut().take());
    let s = ui.camera();
    s.set_live(false);
    s.set_live_ready(false);
    s.set_previewing(false);
    s.set_flying(false);
    if let Some(o) = open {
        // The game's own quit takes a second or two; off the window's thread.
        std::thread::spawn(move || o.live.close());
    }
}

fn send(ui: &AppWindow, c: Cmd) {
    let _ = ui;
    OPEN.with(|o| {
        if let Some(o) = o.borrow().as_ref().filter(|o| o.ready) {
            o.live.send(c);
        }
    });
}

fn ready() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.ready))
}

/// On quitting the app: the game closed before the app ends.
pub(crate) fn close_and_wait() {
    if let Some(o) = OPEN.with(|o| o.borrow_mut().take()) {
        o.live.close();
    }
}

/// The playhead moved: the game goes there (into a freeze too).
pub(super) fn seek(ui: &AppWindow) {
    if ready() {
        if let Some((_, _, at, _, into)) = keys() {
            send(ui, Cmd::Seek { at, into });
        }
    }
}

/// A setting changed: the game shows another Player model, Weapon, look
/// effect, trails or name tags at once (the rest apply when it opens again or in the render).
pub(crate) fn settings_changed(ui: &AppWindow) {
    if !ready() {
        return;
    }
    let Some(item) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item)) else { return };
    let now = APP.with(|a| {
        let a = a.borrow();
        let it = a.items.iter().find(|it| it.id == item)?;
        let s = crate::settings::effective(&a.defaults, &it.over, it.mask);
        Some((crate::runner::worn(it, &s), crate::runner::look_of(&s), crate::runner::trails_of(it, &s)))
    });
    let Some((worn, look, trails)) = now else { return };
    if OPEN
        .with(|o| o.borrow_mut().as_mut().is_some_and(|o| std::mem::replace(&mut o.trails, trails.clone()) != trails))
    {
        send(ui, Cmd::Trails { trails: trails.0, tags: trails.1, runners: trails.2 });
    }
    if OPEN.with(|o| o.borrow_mut().as_mut().is_some_and(|o| std::mem::replace(&mut o.look, look.clone()) != look)) {
        send(ui, Cmd::Look(look));
    }
    if OPEN.with(|o| o.borrow_mut().as_mut().is_some_and(|o| std::mem::replace(&mut o.worn, worn.clone()) != worn)) {
        send(ui, Cmd::Wear { player_model: worn.0, weapon: worn.1.into() });
    }
}

/// A race's runner nudged, or the race lined up again (its start changed): the game lines them up as the
/// lanes show at the paused moment (it skips one that changes nothing).
/// Test input to the game window, as `srl-render live`'s `input` line (SDL's event types, `srl_clock_fly.h`).
pub(super) fn input(ui: &AppWindow, kind: u32, a: i32, b: i32) {
    send(ui, Cmd::Input(kind, a, b));
}

pub(super) fn line_up(ui: &AppWindow) {
    if !ready() {
        return;
    }
    let Some(item) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item)) else { return };
    let race = APP.with(|a| {
        let a = a.borrow();
        let it = a.items.iter().find(|it| it.id == item).filter(|it| it.is_race())?;
        it.job_order()
            .into_iter()
            .map(|k| {
                let r = &it.race[k];
                r.lined.as_ref().map(|l| RunnerStart { tick: l.offset_by(r.offset_ms), timer: l.timer })
            })
            .collect::<Option<Vec<_>>>()
    });
    if let Some(race) = race {
        send(ui, Cmd::LineUp(race));
    }
}

/// The keys changed: the game shows them (when it shows the shots).
pub(super) fn shots_changed(ui: &AppWindow) {
    if ready() && OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.show == Show::Shots && !o.previewing)) {
        if let Some((camera, speed, at, _, into)) = keys() {
            send(ui, Cmd::Shots { camera, speed, at, into });
        }
    }
}

fn set_view(ui: &AppWindow, show: Show) {
    {
        let cam = OPEN.with(|o| {
            let mut o = o.borrow_mut();
            let o = o.as_mut()?;
            o.show = show;
            Some(o.cam)
        });
        let Some(cam) = cam else { return };
        ui.camera().set_view_mode(show as i32);
        match show {
            // A camera of its own: held where the game's camera is now, to fly from.
            Show::Free => send(ui, Cmd::Pose(cam)),
            Show::Own => send(ui, Cmd::Own),
            Show::Shots => shots_changed(ui),
        }
    }
}

/// Set key here: the game's camera, now, as a key at the playhead.
fn set_key(ui: &AppWindow) {
    {
        if !ready() {
            crate::toast::toast_for(ui, "Open the game first: keys come from its camera", 4000);
            return;
        }
        let Some((_, _, at, _, _)) = keys() else { return };
        let hold = [Hold::Player, Hold::Tripod, Hold::Still][HOLD.get().clamp(0, 2) as usize];
        send(ui, Cmd::MakeKey { hold, at, runner: runner_here() });
    }
}

/// The selected key by hand (nearest the playhead) as another kind: the game works it out from the run,
/// so the picture at the key stays the same and only what the camera does after it changes.
fn change_hold(ui: &AppWindow, h: i32) {
    let hold = [Hold::Player, Hold::Tripod, Hold::Still][h.clamp(0, 2) as usize];
    let key = PAGE.with(|p| {
        let p = p.borrow();
        let p = p.as_ref()?;
        let Some(Sel::Shot(i)) = p.sel else { return None };
        let s = p.shots.get(i).filter(|s| s.kind() == Kind::Free)?;
        let key = free::key(s, free::nearest(s, p.head)).clone();
        // The game works on the run's time: a key in a freeze as its moment and seconds into it.
        let key = super::lane::job(Camera { keys: vec![key] }, &p.sections).keys.pop()?;
        with_item(p.item, |it| it.job_camera(&Camera { keys: vec![key] }).keys.pop()).flatten()
    });
    let Some(key) = key.filter(|k| k.hold != hold) else { return };
    if !ready() {
        crate::toast::toast_for(ui, "Open the game first: it knows where the player is", 4000);
        // The column goes back to the key's own kind.
        ui.camera().set_sel_hold(key.hold as i32);
        return;
    }
    send(ui, Cmd::ChangeHold { key, hold });
}

/// Plays the selected shot or section (a second either side), else to the end, in the game; from the
/// playhead when it's inside that (in a freeze, from where it is in it).
fn preview(ui: &AppWindow) {
    {
        if OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.previewing)) {
            send(ui, Cmd::StopPreview);
            return;
        }
        let range = PAGE.with(|p| {
            let p = p.borrow();
            let p = p.as_ref()?;
            // In lane time: a shot's already; a section's ends from the run's, a freeze its whole stretch.
            let u = |t: f64, into: f64| super::lane::u_of(&p.sections, t, into);
            let (from, to) = match p.sel {
                Some(Sel::Shot(i)) if i < p.shots.len() => (p.shots[i].from - 1.0, p.shots[i].to + 1.0),
                Some(Sel::Slow(i)) if i < p.sections.len() => {
                    let s = &p.sections[i];
                    (u(s.from - s.ease_in, 0.0) - 1.0, u(s.to + s.ease_out, s.freeze) + 1.0)
                }
                _ => (p.head, p.lane_len()),
            };
            // The playhead inside what plays: from there, as one expects of Play.
            let from = if p.head > from && p.head < to { p.head } else { from };
            let lane = |u: f64| super::lane::at(&p.sections, u.max(0.0));
            let ((from, into), to) = (lane(from), lane(to).0);
            Some((from.max(0.0), into, to.min(p.run)))
        });
        let Some((from, into, to)) = range else { return };
        let Some((camera, speed, back, _, back_into)) = keys() else { return };
        send(ui, Cmd::Preview { camera, speed, from, into, to, back });
        OPEN.with(|o| {
            o.borrow_mut().as_mut().map(|o| {
                o.previewing = true;
                o.back = (back, back_into)
            })
        });
        ui.camera().set_previewing(true);
    }
}

fn event(weak: &Weak<AppWindow>, e: srl_runner::live::Event) {
    use srl_runner::live::Event;
    let Some(ui) = weak.upgrade() else { return };
    let s = ui.camera();
    match e {
        Event::Say(line) => {
            if !ready() && line != "starting the game" {
                let mut c = line.chars();
                let line: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
                s.set_live_note(line.into());
            }
        }
        Event::Ready { tickrate, .. } => {
            OPEN.with(|o| {
                o.borrow_mut().as_mut().map(|o| {
                    o.ready = true;
                    o.tickrate = tickrate
                })
            });
            show_step(&ui);
            s.set_live_ready(true);
            s.set_live_note("Ready".into());
            seek(&ui);
            shots_changed(&ui);
            settings_changed(&ui);
        }
        Event::View(v) => {
            OPEN.with(|o| {
                if let Some(o) = o.borrow_mut().as_mut() {
                    o.cam = v.cam;
                    o.fps = v.fps;
                    // Flying (or R, F) gives the game a camera of its own.
                    if (v.flying || v.taken) && o.show != Show::Free {
                        o.show = Show::Free;
                        s.set_view_mode(1);
                    }
                }
            });
            s.set_flying(v.flying);
            s.set_live_note(
                format!(
                    "{} {} · {:.0} fps · zoom {:.0}°{}",
                    if v.previewing { "Playing" } else { "Paused at" },
                    super::show::secs(v.at),
                    v.fps,
                    v.cam[6],
                    if v.cam[5].abs() > 0.5 { format!(" · roll {:.0}°", v.cam[5]) } else { String::new() }
                )
                .into(),
            );
            let own = if s.get_own_view() { "Showing the player's view" } else { "Showing SourceTV's view" };
            let at = if v.previewing { (v.at, v.into) } else { keys().map_or((v.at, 0.0), |k| (k.2, k.4)) };
            send_note(v.previewing, v.flying, at, own);
            // The playhead follows a preview.
            if v.previewing {
                to_moment(&ui, v.at, v.into);
            }
        }
        Event::KeyPressed => set_key(&ui),
        Event::Pressed(k, shift) => pressed(&ui, k, shift),
        Event::Key(key) => {
            let key = listed(key);
            change(&ui, |p| {
                // At the playhead, in lane time (in a freeze: a key in it like any other).
                let key = CameraKey { t: p.head, freeze: 0.0, ..key };
                let len = p.lane_len();
                let i = free::set_key(&mut p.shots, key, len, p.around);
                p.sel = Some(Sel::Shot(i));
            });
            // The game keeps showing what it showed: its own camera stays where it was flown, to step on and fly from.
            shots_changed(&ui);
            crate::toast::toast_for(&ui, "Key set · step on and fly again for the next", 2500);
        }
        Event::KeyChanged(key) => {
            let key = listed(key);
            change(&ui, |p| {
                let key = super::lane::of_job(&Camera { keys: vec![key] }, &p.sections).keys.remove(0);
                let len = p.lane_len();
                let i = free::set_key(&mut p.shots, key, len, p.around);
                p.sel = Some(Sel::Shot(i));
            });
            shots_changed(&ui);
        }
        Event::PreviewEnded => {
            let back = OPEN.with(|o| {
                o.borrow_mut().as_mut().map(|o| {
                    o.previewing = false;
                    o.back
                })
            });
            s.set_previewing(false);
            if let Some((t, into)) = back {
                to_moment(&ui, t, into);
            }
            shots_changed(&ui);
            push(&ui);
        }
        Event::Ended(why) => {
            OPEN.with(|o| o.borrow_mut().take());
            s.set_live(false);
            s.set_live_ready(false);
            s.set_previewing(false);
            s.set_flying(false);
            if let Some(why) = why {
                crate::toast::toast_for(&ui, &format!("The game closed: {why}"), 6000);
            }
        }
    }
}

/// The playhead at the run's `t`, `into` a freeze there (a preview playing, or over), without moving the game.
fn to_moment(ui: &AppWindow, t: f64, into: f64) {
    let u = PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let p = p.as_mut()?;
        p.head = super::lane::u_of(&p.sections, t, into);
        Some(p.head)
    });
    if let Some(u) = u {
        ui.camera().set_playhead(u as f32);
    }
}

/// For SRL_APP_TEST: whether the game is ready, and the shots' kinds.
pub(super) fn state() -> String {
    let kinds = PAGE.with(|p| {
        p.borrow()
            .as_ref()
            .map(|p| p.shots.iter().map(|s| Kind::name(s.kind())).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    });
    format!("ready {} · shots: {kinds}", ready())
}
