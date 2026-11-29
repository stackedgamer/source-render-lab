// The Camera page (docs/editor-camera.md): a queue item's shots (on the timeline's time, lane.rs) and slow motion (on its run's own time), kept on the item as the job's camera and speed keys; opened from a render on the Edit screen or from the queue, with the game as its live viewfinder.

pub(crate) mod free;
mod lane;
mod live;
mod paths;
mod render;
mod runners;
pub(crate) mod shots;
mod show;
mod slow;
mod test;

pub(crate) use live::{close_and_wait, settings_changed};
pub(crate) use test::step as test_step;

pub(crate) use paths::{next_no, queue_rows, CameraPath, Rendering};
pub(crate) use render::render_event;
pub(crate) use shots::Shots;

use super::ED;
use crate::queue::APP;
use crate::{AppWindow, CameraState, StateOf};
use shots::{Kind, Shot};
use show::{push, show_picture};
use slint::ComponentHandle;
use slow::Section;
use srl_editor::project::{ClipId, MediaId};
use srl_runner::camera::speed::Timeline;
use srl_runner::camera::Speed;
use std::cell::RefCell;

/// A new shot's length, and how long the camera takes to ease into and out of it (seconds of the run).
const SHOT_LEN: f64 = 2.0;
const SHOT_EASE: f64 = 0.7;

#[derive(Clone, Copy, PartialEq)]
enum Sel {
    Shot(usize),
    Slow(usize),
}

type State = (Vec<Shot>, Vec<Section>);

struct Page {
    /// The render on the Edit screen it was opened for (None: opened from the queue).
    clip: Option<ClipId>,
    media: Option<MediaId>,
    item: u64,
    /// Its camera path's number on the item.
    no: u32,
    /// The run's part, seconds.
    run: f64,
    shots: Vec<Shot>,
    sections: Vec<Section>,
    sel: Option<Sel>,
    /// A ◆ was clicked: Delete takes out the selected shot by hand's key, not the shot.
    key: bool,
    /// The playhead, in lane time (`lane.rs`: a freeze takes its length there).
    head: f64,
    undo: Vec<State>,
    redo: Vec<State>,
    /// What was there when the drag in progress started.
    drag: Option<State>,
    /// The project's render: its game time against its video time (to show its picture at the playhead),
    /// from `shown_from` on (the run's seconds where it starts: a camera path's own part).
    shown: Timeline,
    shown_from: f64,
    /// What a shot put into nothing has around it: the player's view, or for SourceTV (no such view yet) a chase.
    around: Kind,
}

impl Page {
    /// The job's camera keys.
    fn camera(&self) -> srl_runner::camera::Camera {
        lane::job(shots::camera(&self.shots), &self.sections)
    }

    /// The playhead's moment of the run, and seconds into a freeze there.
    fn at(&self) -> (f64, f64) {
        lane::at(&self.sections, self.head)
    }

    /// The timeline's length (lane time).
    fn lane_len(&self) -> f64 {
        lane::length(&self.sections, self.run)
    }

    /// The sections changed by `f` (given the playhead's moment), the shots kept on the run with them.
    fn edit_sections(&mut self, f: impl FnOnce(&mut Vec<Section>, f64)) {
        let old = self.sections.clone();
        let t = self.at().0;
        f(&mut self.sections, t);
        lane::follow(&mut self.shots, &old, &self.sections);
    }
}

/// A queue item's keys as the page has them: the shots in lane time (a job file's orbiting freeze made
/// into keys) and the sections.
fn from_job(keys: &Shots) -> (Vec<Shot>, Vec<Section>) {
    let sections = slow::sections(&keys.speed);
    let camera = lane::of_job(&keys.camera.with_freezes(&keys.speed), &sections);
    (shots::shots(&camera), sections)
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

trait CameraOf {
    fn camera(&self) -> CameraState<'_>;
}

impl CameraOf for AppWindow {
    fn camera(&self) -> CameraState<'_> {
        self.global::<CameraState>()
    }
}

/// The selected clip, when it is a render from the queue: its clip, media, queue item, and the camera
/// path it is the video of (None: the item's own video).
fn target() -> Option<(ClipId, MediaId, u64, Option<u32>)> {
    let (clip, media, path) = ED.with(|e| {
        let e = e.borrow();
        let c = e.selected.and_then(|id| e.project.clip(id))?;
        let m = e.project.media(c.media).filter(|m| m.video && m.origin.is_some())?;
        Some((c.id, m.id, m.path.clone()))
    })?;
    let (item, no) = APP.with(|a| {
        a.borrow().items.iter().find_map(|it| {
            if let Some(p) = it.paths.iter().find(|p| p.done.as_ref().is_some_and(|d| same_file(d, &path))) {
                return Some((it.id, Some(p.no)));
            }
            it.output.as_ref().is_some_and(|o| same_file(o, &path)).then_some((it.id, None))
        })
    })?;
    Some((clip, media, item, no))
}

fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    let full = |p: &std::path::Path| srl_runner::session::full_path(p).unwrap_or(p.to_path_buf());
    full(a) == full(b)
}

/// The clip column's Camera row: shown for a render made here; for a camera path's video its name.
pub(super) fn show_row(ui: &AppWindow) {
    let t = target();
    let s = ui.camera();
    s.set_available(t.is_some());
    let name = t.and_then(|(_, _, item, no)| {
        APP.with(|a| {
            let a = a.borrow();
            let it = a.items.iter().find(|it| it.id == item)?;
            let p = it.paths.iter().find(|p| Some(p.no) == no)?;
            Some(format!("Camera path {}", p.name(it.clip_secs(), it.kind == crate::queue::Kind::SourceTv)))
        })
    });
    s.set_changed(name.is_some());
    let item = t.map(|(_, _, item, _)| item);
    s.set_can_path(
        APP.with(|a| a.borrow().items.iter().find(|it| Some(it.id) == item).is_none_or(|it| it.takes_camera())),
    );
    s.set_summary(name.unwrap_or_default().into());
    // The clip it was opened for is gone or another is selected: back to the edit.
    let open = PAGE.with(|p| p.borrow().as_ref().and_then(|p| p.clip));
    if s.get_open() && open.is_some_and(|c| Some(c) != t.map(|t| t.0)) {
        close(ui);
    }
}

pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    let on = |f: fn(&AppWindow)| {
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                f(&ui);
            }
        }
    };
    ui.camera().on_open_page(on(open));
    ui.camera().on_close_page(on(close));
    ui.camera().on_undo(on(|ui| step(ui, true)));
    ui.camera().on_redo(on(|ui| step(ui, false)));
    ui.camera().on_add_slow(on(|ui| {
        change(ui, |p| {
            let run = p.run;
            p.edit_sections(|l, t| slow::add_section(l, t, t + 1.0, 0.5, 0.5, run))
        })
    }));
    ui.camera().on_add_freeze(on(|ui| {
        change(ui, |p| {
            let t = p.at().0;
            p.edit_sections(slow::add_freeze);
            p.head = lane::u_of(&p.sections, t, 0.0);
            p.sel = p.sections.iter().position(|s| s.is_freeze() && s.from == t).map(Sel::Slow);
        })
    }));
    // With a ◆ picked, its key alone (deleting a freeze's whole camera by accident is easy).
    ui.camera().on_delete(on(|ui| {
        change(ui, |p| {
            if p.key {
                delete_key(p);
                return;
            }
            match p.sel.take() {
                Some(Sel::Shot(i)) if i < p.shots.len() => shots::remove(&mut p.shots, i),
                Some(Sel::Slow(i)) if i < p.sections.len() => p.edit_sections(|l, _| {
                    l.remove(i);
                }),
                _ => {}
            }
        })
    }));
    ui.camera().on_delete_key(on(|ui| change(ui, delete_key)));
    // Every shot and slow motion (the bar asked first; Undo brings them back).
    ui.camera().on_clear_all(on(|ui| {
        change(ui, |p| {
            p.shots.clear();
            p.sections.clear();
            p.sel = None;
        })
    }));
    ui.camera().on_render(on(render::start));
    ui.camera().on_stop_render(on(|ui| {
        crate::runner::stop_render(ui);
    }));
    let w = weak.clone();
    ui.camera().on_seek(move |t| {
        if let Some(ui) = w.upgrade() {
            move_playhead(&ui, t as f64);
        }
    });
    let w = weak.clone();
    ui.camera().on_step(move |dir, shift, one_tick| {
        if let Some(ui) = w.upgrade() {
            // With the game open in ticks (live.rs), else tenths of a second.
            let seconds = if one_tick {
                0.01
            } else if shift {
                1.0
            } else {
                0.1
            };
            let d = live::step_seconds(shift, one_tick).unwrap_or(seconds);
            let at = PAGE.with(|p| p.borrow().as_ref().map(|p| p.head)).unwrap_or(0.0);
            move_playhead(&ui, at + dir.signum() as f64 * d);
        }
    });
    live::wire(ui);
    let w = weak.clone();
    ui.state().on_open_camera(move |i, no| {
        if let Some(ui) = w.upgrade() {
            if let Some(id) = APP.with(|a| a.borrow().items.get(i as usize).map(|it| it.id)) {
                open_queue(&ui, id, u32::try_from(no).ok());
            }
        }
    });
    let w = weak.clone();
    // A camera path's ✕ in the queue (the row asked first): it goes, its video stays in the folder.
    ui.state().on_delete_camera_path(move |i, no| {
        if let Some(ui) = w.upgrade() {
            APP.with(|a| {
                if let Some(it) = a.borrow_mut().items.get_mut(i as usize) {
                    it.paths.retain(|p| p.no as i32 != no);
                }
            });
            crate::queue::refresh(&ui);
            crate::saved::save_soon(&ui);
            crate::toast::toast_for(&ui, &format!("Camera path #{no} deleted · its video stays in the folder"), 4000);
        }
    });
    let w = weak.clone();
    ui.camera().on_add_shot(move |k| {
        if let Some(ui) = w.upgrade() {
            let mut placed = None;
            change(&ui, |p| {
                let len = p.lane_len();
                let at = p.head.min((len - 0.5).max(0.0));
                let kind = Kind::ALL[k.clamp(0, 3) as usize];
                // In a freeze: to its end (the camera eases in before it and out after it).
                let (t, into) = p.at();
                let to = match p.sections.iter().find(|s| s.is_freeze() && (s.from - t).abs() < 1e-6) {
                    Some(f) if f.freeze - into > 0.3 => at + f.freeze - into,
                    _ => at + SHOT_LEN,
                };
                placed = shots::insert(&mut p.shots, kind, at, to.min(len), SHOT_EASE, len, p.around);
                if let Some((from, _)) = placed {
                    p.sel = p.shots.iter().position(|s| s.from == from).map(Sel::Shot);
                }
            });
            if placed.is_none() {
                no_room(&ui);
            }
        }
    });
    let w = weak.clone();
    ui.camera().on_moment(move |_| {
        if let Some(ui) = w.upgrade() {
            let mut placed = None;
            change(&ui, |p| {
                let len = p.lane_len();
                let at = p.head.min((len - SHOT_LEN).max(0.0));
                let old = p.sections.clone();
                let to_run = |u: f64| lane::at(&old, u).0;
                placed = shots::slow_orbit(&mut p.shots, &mut p.sections, at, (len, p.run), p.around, &to_run);
                lane::follow(&mut p.shots, &old, &p.sections);
                if let Some((from, _)) = placed {
                    p.sel = p.shots.iter().position(|s| s.from == from).map(Sel::Shot);
                }
            });
            if placed.is_none() {
                no_room(&ui);
            }
        }
    });
    let w = weak.clone();
    ui.camera().on_select(move |what, i| {
        if let Some(ui) = w.upgrade() {
            PAGE.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    // what below 0: nothing selected (Preview then plays from the playhead on).
                    p.key = what == 3;
                    p.sel = match what {
                        0 | 3 => Some(Sel::Shot(i as usize)),
                        1 => Some(Sel::Slow(i as usize)),
                        _ => None,
                    };
                }
            });
            // A freeze: the playhead at its start.
            let at = PAGE.with(|p| {
                let p = p.borrow();
                let p = p.as_ref()?;
                let s = p.sections.get(i as usize).filter(|s| what == 1 && s.is_freeze())?;
                Some(lane::u_of(&p.sections, s.from, 0.0))
            });
            if let Some(t) = at {
                move_playhead(&ui, t);
            }
            push(&ui);
        }
    });
    let w = weak.clone();
    ui.camera().on_drag(move |what, i, edge, by, done| {
        if let Some(ui) = w.upgrade() {
            // A runner's lane (a race): its offset, kept on the queue item.
            if what == 4 {
                runners::drag(&ui, i as usize, by as f64, done);
                return;
            }
            let mut moved_to = None;
            live(&ui, done, |p| {
                let i = i as usize;
                let by = by as f64;
                match (what, edge) {
                    // A shot by hand's key (`edge`: which one), the playhead on it once let go.
                    (3, k) if i < p.shots.len() && p.shots[i].kind() == Kind::Free => {
                        let len = p.lane_len();
                        moved_to = Some(free::move_key(&mut p.shots, i, k.max(0) as usize, by, len));
                    }
                    (0, _) if i < p.shots.len() => {
                        let len = p.lane_len();
                        shots::drag(&mut p.shots, i, edge, by, len)
                    }
                    (1, 2) if i < p.sections.len() && !p.sections[i].is_freeze() => {
                        let s = &mut p.sections[i];
                        s.speed = (s.speed + by * 0.95).clamp(srl_runner::camera::speed::SLOWEST, 2.0);
                    }
                    (1, _) if i < p.sections.len() => {
                        let run = p.run;
                        p.edit_sections(|l, _| slow::drag_section(l, i, edge, by, run))
                    }
                    _ => {}
                }
            });
            if let Some(t) = moved_to.filter(|_| done) {
                move_playhead(&ui, t);
            }
        }
    });
    let w = weak.clone();
    ui.camera().on_runner_reset(move |k| {
        if let Some(ui) = w.upgrade() {
            runners::reset(&ui, k as usize);
        }
    });
    let w = weak.clone();
    ui.camera().on_start_line_here(move || {
        if let Some(ui) = w.upgrade() {
            runners::start_line_here(&ui);
        }
    });
    let w = weak.clone();
    ui.camera().on_set_kind(move |k| {
        if let Some(ui) = w.upgrade() {
            change(&ui, |p| {
                let kind = Kind::ALL[k.clamp(0, 3) as usize];
                if kind == Kind::Player && p.around != Kind::Player {
                    return;
                }
                if let Some(Sel::Shot(i)) = p.sel {
                    if let Some(s) = p.shots.get_mut(i) {
                        let follow = s.a.follow;
                        (s.a, s.b, s.mid) = (kind.key(s.from), kind.key(s.to), vec![]);
                        (s.a.follow, s.b.follow) = (follow, follow);
                    }
                }
            });
        }
    });
    let w = weak.clone();
    ui.camera().on_set_follow(move |k| {
        if let Some(ui) = w.upgrade() {
            change(&ui, |p| {
                if let Some(Sel::Shot(i)) = p.sel {
                    if let Some(s) = p.shots.get_mut(i) {
                        let follow = Some(k.max(0) as usize);
                        for key in std::iter::once(&mut s.a).chain(std::iter::once(&mut s.b)).chain(s.mid.iter_mut()) {
                            key.follow = follow;
                        }
                    }
                }
            });
        }
    });
    let w = weak;
    ui.camera().on_set_value(move |which, v, done| {
        if let Some(ui) = w.upgrade() {
            live(&ui, done, |p| set_value(p, which, v as f64));
        }
    });
}

fn set_value(p: &mut Page, which: i32, v: f64) {
    match p.sel {
        // By hand: the key nearest the playhead.
        Some(Sel::Shot(i)) if i < p.shots.len() && p.shots[i].kind() == Kind::Free => {
            let n = free::nearest(&p.shots[i], p.head);
            free::edit_key(&mut p.shots[i], n, |k| match which {
                0 => k.distance = v.clamp(0.0, 5000.0),
                1 => k.height = v.clamp(-2000.0, 5000.0),
                2 => k.angle = v.clamp(-3600.0, 3600.0),
                4 => k.fov = v.clamp(10.0, 150.0),
                9 => k.roll = v.clamp(-180.0, 180.0),
                _ => {}
            });
        }
        Some(Sel::Shot(i)) if i < p.shots.len() => {
            let s = &mut p.shots[i];
            for k in [&mut s.a, &mut s.b] {
                match which {
                    0 => k.distance = v.clamp(0.0, 5000.0),
                    1 => k.height = v.clamp(-2000.0, 5000.0),
                    2 => k.angle = v.clamp(-3600.0, 3600.0),
                    3 => k.turns = v.clamp(-10.0, 10.0),
                    4 => k.fov = v.clamp(10.0, 150.0),
                    5 => k.smooth = v.clamp(0.0, 10.0),
                    _ => {}
                }
            }
        }
        Some(Sel::Slow(i)) if i < p.sections.len() && p.sections[i].is_freeze() => {
            if which == 10 {
                p.edit_sections(|l, _| l[i].freeze = v.clamp(0.1, srl_runner::camera::speed::LONGEST_FREEZE));
            }
        }
        // Down to 0 %: the run stops, a freeze.
        Some(Sel::Slow(i)) if i < p.sections.len() && which == 6 && v < 1.0 => {
            p.edit_sections(|l, _| slow::to_freeze(&mut l[i]))
        }
        Some(Sel::Slow(i)) if i < p.sections.len() => {
            let s = &mut p.sections[i];
            match which {
                6 => {
                    s.speed = (v / 100.0).clamp(srl_runner::camera::speed::SLOWEST, srl_runner::camera::speed::FASTEST)
                }
                7 => s.ease_in = v.clamp(0.0, s.from),
                8 => s.ease_out = v.max(0.0),
                _ => {}
            }
        }
        _ => {}
    }
}

/// A race's runners changed (lined up, a colour): its lanes again, if the page is open on it, and the open game's line-up.
pub(crate) fn race_changed(ui: &AppWindow) {
    if PAGE.with(|p| p.borrow().is_some()) {
        push(ui);
        // A new line-up (the race's start changed): the open game's runners move with it.
        live::line_up(ui);
    }
}

/// Who is in a race or followed changed: the page open on it closes (its open game has the old runners).
pub(crate) fn close_page_of(ui: &AppWindow, item: u64) {
    if PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.item == item)) {
        close(ui);
    }
}

/// Opens the page for the selected clip's render: its camera path, or for the item's own video a new one.
fn open(ui: &AppWindow) {
    let Some((clip, media, item, no)) = target() else {
        crate::toast::toast_for(ui, "Only a render from the queue can get a camera", 4000);
        return;
    };
    let shown = ED.with(|e| {
        let e = e.borrow();
        let o = e.project.media(media).and_then(|m| m.origin.as_ref())?;
        let speed = o.job.get("speed").and_then(|s| Speed::from_json(s).ok()).unwrap_or_default();
        Some((speed, o.start))
    });
    let (speed, start) = shown.unwrap_or_default();
    if !open_page(ui, item, no, Some((clip, media))) {
        return;
    }
    PAGE.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            let from = APP.with(|a| {
                a.borrow().items.iter().find(|it| it.id == item).map(|it| it.secs(start) - it.secs(it.start))
            });
            p.shown_from = from.unwrap_or(0.0).max(0.0);
            p.shown = speed.timeline((p.run - p.shown_from).max(0.1));
        }
    });
    show_picture(ui);
}

/// Opens the page for a queue item's camera path `no` (None: a new one), on its own screen; its panel
/// opens the game when asked.
pub(crate) fn open_queue(ui: &AppWindow, item: u64, no: Option<u32>) {
    let stv = APP.with(|a| a.borrow().items.iter().any(|it| it.id == item && it.kind == crate::queue::Kind::SourceTv));
    if stv && APP.with(|a| a.borrow().items.iter().any(|it| it.id == item && it.follow.is_none())) {
        crate::toast::toast_for(ui, "Pick a player to follow first: the camera goes round them", 5000);
        return;
    }
    open_page(ui, item, no, None);
}

/// The page on camera path `no` of `item` (None: a new one), opened from a clip (`from`) or the queue.
fn open_page(ui: &AppWindow, item: u64, no: Option<u32>, from: Option<(ClipId, MediaId)>) -> bool {
    if APP.with(|a| a.borrow().items.iter().any(|it| it.id == item && !it.takes_camera())) {
        crate::toast::toast_for(ui, "Camera paths don't work in Momentum Mod yet", 5000);
        return false;
    }
    let found = APP.with(|a| {
        let mut a = a.borrow_mut();
        let it = a.items.iter_mut().find(|it| it.id == item)?;
        let no = match no {
            Some(no) => no,
            None => {
                let no = next_no(&it.paths);
                it.paths.push(CameraPath::new(no));
                no
            }
        };
        let keys = it.paths.iter().find(|p| p.no == no)?.keys.clone();
        Some((no, keys, it.secs(it.end) - it.secs(it.start), it.kind == crate::queue::Kind::SourceTv))
    });
    let Some((no, keys, run, stv)) = found else { return false };
    let run = run.max(0.1);
    let (shots, sections) = from_job(&keys);
    PAGE.with(|p| {
        *p.borrow_mut() = Some(Page {
            clip: from.map(|f| f.0),
            media: from.map(|f| f.1),
            item,
            no,
            run,
            shots,
            sections,
            sel: None,
            key: false,
            head: 0.0,
            undo: vec![],
            redo: vec![],
            drag: None,
            shown: Speed::default().timeline(run),
            shown_from: 0.0,
            around: if stv { Kind::Chase } else { Kind::Player },
        })
    });
    let from_queue = from.is_none();
    ui.camera().set_from_queue(from_queue);
    ui.camera().set_open(true);
    // The render settings under the shots are this item's.
    select_item(ui);
    ui.camera().set_own_view(!stv);
    if from_queue {
        ui.state().set_mode(2);
    }
    push(ui);
    true
}

/// The page's queue item selected, so the settings column shows (and changes) its settings.
fn select_item(ui: &AppWindow) {
    let Some(item) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.item)) else { return };
    if let Some(i) = APP.with(|a| a.borrow().items.iter().position(|it| it.id == item)) {
        ui.state().invoke_select(i as i32);
    }
}

fn close(ui: &AppWindow) {
    live::close_game(ui);
    // A camera path left with nothing on it and never rendered goes.
    if let Some((item, no)) = PAGE.with(|p| p.borrow().as_ref().map(|p| (p.item, p.no))) {
        APP.with(|a| {
            if let Some(it) = a.borrow_mut().items.iter_mut().find(|it| it.id == item) {
                it.paths.retain(|p| p.no != no || !p.is_empty() || p.done.is_some());
            }
        });
    }
    ui.camera().set_open(false);
    if ui.camera().get_from_queue() {
        ui.state().set_mode(0);
        crate::queue::refresh(ui);
    } else {
        super::refresh(ui);
    }
}

/// The playhead to `u` (lane time: through a freeze too), the game with it.
pub(super) fn move_playhead(ui: &AppWindow, u: f64) {
    let Some(u) = PAGE.with(|p| {
        p.borrow_mut().as_mut().map(|p| {
            p.head = u.clamp(0.0, p.lane_len());
            p.head
        })
    }) else {
        return;
    };
    ui.camera().set_playhead(u as f32);
    show_picture(ui);
    live::seek(ui);
    push(ui);
}

/// An edit on the page: one undo step, written to the queue item.
/// A shot button where keys by hand leave no room: say so (a shot never takes a key out).
fn no_room(ui: &AppWindow) {
    crate::toast::toast_for(ui, "No room between these keys by hand: move the playhead or delete a key", 5000);
}

fn change(ui: &AppWindow, f: impl FnOnce(&mut Page)) {
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        let before = (p.shots.clone(), p.sections.clone());
        f(p);
        if (p.shots.clone(), p.sections.clone()) != before {
            p.undo.push(before);
            p.redo.clear();
        }
    });
    store(ui);
}

/// A change while dragging, applied to what was there when the drag started; one undo step on release.
fn live(ui: &AppWindow, done: bool, f: impl FnOnce(&mut Page)) {
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        let base = p.drag.get_or_insert_with(|| (p.shots.clone(), p.sections.clone())).clone();
        (p.shots, p.sections) = base.clone();
        f(p);
        if done {
            p.drag = None;
            if (p.shots.clone(), p.sections.clone()) != base {
                p.undo.push(base);
                p.redo.clear();
            }
        }
    });
    store(ui);
}

fn step(ui: &AppWindow, back: bool) {
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        let (from, to) = if back { (&mut p.undo, &mut p.redo) } else { (&mut p.redo, &mut p.undo) };
        if let Some(s) = from.pop() {
            to.push((p.shots.clone(), p.sections.clone()));
            (p.shots, p.sections) = s;
            p.sel = None;
        }
    });
    store(ui);
}

/// The page's shots and slow motion onto its queue item (saved with the queue), and shown.
fn store(ui: &AppWindow) {
    let keys = PAGE.with(|p| {
        p.borrow().as_ref().map(|p| (p.item, p.no, Shots { camera: p.camera(), speed: slow::speed(&p.sections) }))
    });
    if let Some((id, no, keys)) = keys {
        APP.with(|a| {
            let mut a = a.borrow_mut();
            let path =
                a.items.iter_mut().find(|it| it.id == id).and_then(|it| it.paths.iter_mut().find(|p| p.no == no));
            if let Some(path) = path {
                path.keys = keys;
            }
        });
        crate::saved::save_soon(ui);
    }
    push(ui);
    live::shots_changed(ui);
}

/// The key the column shows (nearest the playhead) out of the selected shot by hand.
fn delete_key(p: &mut Page) {
    if let Some(Sel::Shot(i)) = p.sel {
        if p.shots.get(i).is_some_and(|s| s.kind() == Kind::Free) {
            let n = free::nearest(&p.shots[i], p.head);
            let len = p.shots.len();
            free::remove_key(&mut p.shots, i, n);
            if p.shots.len() != len {
                p.sel = None;
                p.key = false;
            }
        }
    }
}
