// The queue: the files to render and their state (what the window shows of them: shown.rs).

use crate::maps::{map_action, Listing, MapKey, MapState};
use crate::overview::{Follow, Look};
use crate::runner::{check_items, start_render};
use crate::settings::default_settings;
use crate::speed_estimate::SpeedTable;
use crate::{lab_dir, sourcejump, AppWindow, PathBuf, Settings, StateOf};
use slint::{ComponentHandle, SharedString, Weak};
use srl_runner::game::profile::{Profile, CSS, MOMENTUM};
use std::cell::RefCell;
use std::sync::mpsc;

pub(crate) mod race;
mod race_group;
mod shown;
mod to_replay;
mod upgrade;
pub(crate) use shown::refresh;

#[derive(Clone, PartialEq)]
pub(crate) enum Kind {
    Replay,
    Demo,
    SourceTv,
}

impl Kind {
    /// As the window's rows and clip card take it.
    pub(crate) fn index(&self) -> i32 {
        match self {
            Kind::Replay => 0,
            Kind::Demo => 1,
            Kind::SourceTv => 2,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum State {
    Checking,
    Ready,
    Rendering,
    Done,
    Failed,
}

#[derive(Clone)]
pub(crate) struct Item {
    pub(crate) id: u64, // stays the same while the queue changes around it
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// The game it plays in (from the file; CS:S until it is read).
    pub(crate) game: &'static Profile,
    pub(crate) map: String,
    pub(crate) recorder: String,
    pub(crate) ticks: bool, // range in demo ticks (else seconds)
    pub(crate) tickrate: f64,
    pub(crate) length: f64,
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) view: (f64, f64),
    pub(crate) follow: Option<Follow>, // SourceTV: whom to follow (None: its own camera)
    /// Its camera paths (the Camera page): each rendered over its own part into a video of its own.
    pub(crate) paths: Vec<crate::editor::camera::CameraPath>,
    /// Unticked in the queue: the queue's render leaves it out (a render of it alone still runs).
    pub(crate) skip: bool,
    pub(crate) look: Look, // a demo's overview: who played when
    pub(crate) over: Settings,
    pub(crate) mask: u64,
    pub(crate) state: State,
    pub(crate) progress: f32,
    pub(crate) status: String,
    pub(crate) output: Option<PathBuf>,
    pub(crate) missing_map: Option<String>, // the map isn't on this PC (see App::maps)
    pub(crate) missing_game: bool,          // its game wasn't found (game_folders.rs)
    pub(crate) run_line: Option<String>,    // a SourceJump or Momentum run: style and time
    /// Put back from the saved queue and not read since: its saved part of the
    /// file (in the file's units), which the first good check applies, with
    /// its done video (saved/). An empty part: the whole file.
    pub(crate) restored: Option<(f64, f64)>,
    /// Being made into a replay (to_replay.rs).
    pub(crate) converting: bool,
    /// A replay that doesn't name its map: it takes one, for a copy (upgrade.rs).
    pub(crate) needs_map: bool,
    /// A failure's full story behind its short status (the row's ?); shown only while it has failed.
    pub(crate) status_detail: String,
    /// A KSF replay whose tickrate couldn't be told: refused (the row's short line and its ?).
    pub(crate) rate_unknown: bool,
    /// A race (race.rs): its runners, two or more (empty: one replay, `path`), and which is followed (`path` is
    /// its file).
    pub(crate) race: Vec<race::RaceRunner>,
    pub(crate) followed: usize,
}

impl Item {
    /// A CS:S replay: its bot can be given a weapon (Momentum's replays and demos show what was held).
    pub(crate) fn holds_weapon(&self) -> bool {
        self.kind == Kind::Replay
            && self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("replay") || e.eq_ignore_ascii_case("rec"))
    }
    /// The row plays this file: its own, or one of its race's.
    pub(crate) fn holds_file(&self, p: &std::path::Path) -> bool {
        self.path == p || self.race.iter().any(|r| r.path == p)
    }
    /// Camera paths work in its game: they need the clock and srl_tickrate, which Momentum (Strata) lacks.
    pub(crate) fn takes_camera(&self) -> bool {
        self.game.folder != MOMENTUM.folder
    }
    /// Weather works in its game: Momentum's maps can't be read for it yet and its game gives no camera (docs/weather.md).
    pub(crate) fn takes_weather(&self) -> bool {
        self.game.folder != MOMENTUM.folder
    }
    /// A CS:S file: its followed player can wear another of CS:S's models on camera keys.
    pub(crate) fn wears_css_model(&self) -> bool {
        self.game.folder == CSS.folder
    }
    pub(crate) fn secs(&self, v: f64) -> f64 {
        if self.ticks {
            v / self.tickrate
        } else {
            v
        }
    }
    pub(crate) fn clip_secs(&self) -> f64 {
        self.secs(self.end) - self.secs(self.start)
    }
    pub(crate) fn fit_view(&mut self) {
        let len = self.end - self.start;
        self.view = if len > self.length * 0.4 {
            (0.0, self.length)
        } else {
            let pad = (len * 1.2).max(self.length * 0.01);
            ((self.start - pad).max(0.0), (self.end + pad).min(self.length))
        };
    }
}

pub(crate) struct App {
    pub(crate) items: Vec<Item>,
    pub(crate) defaults: Settings,
    pub(crate) sel: Option<usize>,
    pub(crate) scope_defaults: bool,
    pub(crate) render: Option<crate::runner::Running>,
    pub(crate) speed: SpeedTable,
    pub(crate) next_id: u64,
    /// Maps that files in the queue need and this PC doesn't have.
    pub(crate) maps: std::collections::HashMap<MapKey, MapState>,
    pub(crate) downloads: Option<mpsc::Sender<(&'static Profile, String, Listing)>>,
}

thread_local! {
    pub(crate) static APP: RefCell<App> = RefCell::new(App {
        items: vec![], defaults: default_settings(), sel: None, scope_defaults: false, render: None,
        speed: SpeedTable::load(), next_id: 0, maps: Default::default(), downloads: None,
    });
}

pub(crate) fn fmt_time(s: f64, frac: bool) -> String {
    let s = s.max(0.0);
    let h = (s / 3600.0) as u64;
    let m = ((s % 3600.0) / 60.0) as u64;
    let x = s % 60.0;
    let ss = if frac { format!("{:05.2}", x) } else { format!("{:02}", x as u64) };
    if h > 0 {
        format!("{h}:{m:02}:{ss}")
    } else {
        format!("{m}:{ss}")
    }
}

/// A new queue item for this file, to be checked; its own settings start as `over`.
pub(crate) fn new_item(id: u64, path: PathBuf, over: Settings) -> Item {
    let replay = srl_runner::replay::file::has_replay_extension(&path);
    Item {
        id,
        name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        path,
        kind: if replay { Kind::Replay } else { Kind::Demo },
        game: &CSS,
        map: "…".into(),
        recorder: String::new(),
        ticks: false,
        tickrate: 100.0,
        length: 1.0,
        // Empty until the file is read: nothing to save as its part.
        start: 0.0,
        end: 0.0,
        view: (0.0, 1.0),
        follow: None,
        paths: vec![],
        skip: false,
        look: Look::None,
        over,
        mask: 0,
        state: State::Checking,
        progress: 0.0,
        status: String::new(),
        status_detail: String::new(),
        output: None,
        missing_map: None,
        missing_game: false,
        needs_map: false,
        rate_unknown: false,
        run_line: None,
        restored: None,
        converting: false,
        race: vec![],
        followed: 0,
    }
}

/// Adds files to the queue and checks them with the runner.
pub(crate) fn add_paths(weak: Weak<AppWindow>, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    // The runner reads paths relative to its job file, so hand it full ones.
    let paths: Vec<PathBuf> = paths.into_iter().map(|p| srl_runner::session::full_path(&p).unwrap_or(p)).collect();
    // A file already in the queue is selected, not added again (a second row of the same run; Windows test, 2026-11-26).
    let (paths, already): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| APP.with(|a| !a.borrow().items.iter().any(|it| it.holds_file(p))));
    if let Some(p) = already.first() {
        APP.with(|a| {
            let mut a = a.borrow_mut();
            a.sel = a.items.iter().position(|it| it.holds_file(p));
        });
        if let Some(ui) = weak.upgrade() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::toast::toast_for(&ui, &format!("{name} is already in the queue"), 4000);
            refresh(&ui);
        }
    }
    if paths.is_empty() {
        return;
    }
    let ids = APP.with(|a| {
        let mut a = a.borrow_mut();
        let mut ids = vec![];
        for p in &paths {
            let d = a.defaults.clone();
            a.next_id += 1;
            let id = a.next_id;
            ids.push(id);
            let mut it = new_item(id, p.clone(), d);
            if let Some((name, line)) = sourcejump::describe(p).or_else(|| crate::momentum::describe(p)) {
                it.name = name;
                it.run_line = Some(line);
            }
            // Beside the rows of its map, so runs that could race sit together (race_group.rs).
            let at = race_group::place_for(&a.items, p);
            a.items.insert(at, it);
            if let Some(s) = a.sel.filter(|&s| s >= at) {
                a.sel = Some(s + 1);
            }
        }
        if a.sel.is_none() {
            a.sel = a.items.iter().position(|it| it.id == ids[0]);
        }
        ids
    });
    check_items(weak, ids);
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    race::wire(ui);
    race_group::wire(ui);
    let weak = ui.as_weak();
    ui.state().on_clip_label({
        move |v| {
            APP.with(|a| {
                let a = a.borrow();
                let Some(it) = a.sel.map(|i| &a.items[i]) else { return SharedString::new() };
                fmt_time(it.secs(v as f64), !it.ticks).into()
            })
        }
    });
    ui.state().on_add_files({
        let weak = weak.clone();
        move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .set_title("Add replays or demos")
                    .add_filter("Replays and demos", &["replay", "mtv", "rec", "dem"])
                    .set_directory(lab_dir().join("data"))
                    .pick_files()
                    .unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        add_paths(ui.as_weak(), picked);
                    }
                });
            });
        }
    });
    ui.state().on_map_action({
        let weak = weak.clone();
        // A row's missing piece: its game's folder, else its map.
        move |i| {
            if APP.with(|a| a.borrow().items.get(i as usize).is_some_and(|it| it.missing_game)) {
                crate::game_folders::pick(weak.clone(), i as usize)
            } else {
                map_action(weak.clone(), i as usize)
            }
        }
    });
    ui.state().on_make_replay({
        let weak = weak.clone();
        move |i| to_replay::make_replay(weak.clone(), i as usize)
    });
    ui.state().on_copy_replay({
        let weak = weak.clone();
        move |i, map| upgrade::copy_replay(weak.clone(), i as usize, &map)
    });
    ui.state().on_select({
        let weak = weak.clone();
        move |i| {
            APP.with(|a| a.borrow_mut().sel = Some(i as usize));
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.state().on_tick({
        let weak = weak.clone();
        move |i| {
            APP.with(|a| {
                if let Some(it) = a.borrow_mut().items.get_mut(i as usize) {
                    it.skip = !it.skip;
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.state().on_remove({
        let weak = weak.clone();
        move |i| {
            APP.with(|a| {
                let mut a = a.borrow_mut();
                let i = i as usize;
                if i < a.items.len() {
                    a.items.remove(i);
                }
                a.sel = if a.items.is_empty() { None } else { Some(a.sel.unwrap_or(0).min(a.items.len() - 1)) };
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.state().on_range_changed({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let c = ui.state().get_clip_info();
            let id = APP.with(|a| {
                let mut a = a.borrow_mut();
                let i = a.sel?;
                let it = &mut a.items[i];
                let snap = |v: f32| if it.ticks { (v as f64).round() } else { ((v as f64) * 100.0).round() / 100.0 };
                it.start = snap(c.start);
                it.end = snap(c.end);
                Some(it.id)
            });
            refresh(&ui);
            // Re-zoom a moment later, so the handle doesn't jump under the mouse;
            // the item changed, even if another is selected by then.
            let weak = weak.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
                APP.with(|a| {
                    if let Some(it) = a.borrow_mut().items.iter_mut().find(|it| Some(it.id) == id) {
                        it.fit_view();
                    }
                });
                if let Some(ui) = weak.upgrade() {
                    refresh(&ui);
                }
            });
        }
    });
    ui.state().on_whole_file({
        let weak = weak.clone();
        move || {
            APP.with(|a| {
                let mut a = a.borrow_mut();
                if let Some(i) = a.sel {
                    let it = &mut a.items[i];
                    it.start = 0.0;
                    it.end = it.length;
                    it.fit_view();
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.state().on_render_all({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                start_render(&ui);
            }
        }
    });
}
