// A race row (docs/race.md, docs/app.md): several replays of one map in one video, one followed, the others
// beside it as ghosts; its runners, who is followed, and how each is lined up (the runner's `race::lined`).

use super::{check_items, refresh, Item, APP};
use crate::{AppWindow, RaceRunnerRow, StateOf};
use slint::{ComponentHandle, Weak};
use srl_runner::replay::race::{Lined, LinedBy, Runner, GHOST_COLOURS, MAX_RUNNERS};
use std::path::{Path, PathBuf};

/// The colours a runner can be given, in order (the runner's, then white); a long race's repeat.
pub(crate) const COLOURS: [[u8; 3]; 8] = [
    GHOST_COLOURS[0],
    GHOST_COLOURS[1],
    GHOST_COLOURS[2],
    GHOST_COLOURS[3],
    GHOST_COLOURS[4],
    GHOST_COLOURS[5],
    GHOST_COLOURS[6],
    [235, 235, 235],
];

/// The colour fewest runners have (the first of those): each once, then each again.
pub(crate) fn least_used(taken: impl Iterator<Item = [u8; 3]> + Clone) -> [u8; 3] {
    *COLOURS.iter().min_by_key(|c| taken.clone().filter(|t| t == *c).count()).unwrap_or(&COLOURS[0])
}

#[derive(Clone, Debug)]
pub(crate) struct RaceRunner {
    pub(crate) path: PathBuf,
    pub(crate) colour: [u8; 3],
    /// Nudged by hand on the Camera page: later (positive) or sooner than the automatic line-up, ms.
    pub(crate) offset_ms: f64,
    /// The player's name (the info file's: a SourceJump run's, or the demo's player), else the file's; their tag.
    pub(crate) name: String,
    /// Renamed by hand (kept in the saved queue).
    pub(crate) renamed: bool,
    /// "22.530 s · SourceJump run 2763"
    pub(crate) line: String,
    /// How the runner lined it up (None until read, or when it couldn't be).
    pub(crate) lined: Option<Lined>,
}

/// A runner's name as a job takes it: one line, trimmed, at most 64 characters.
pub(crate) fn clean_name(name: &str) -> String {
    let one_line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one_line.trim().chars().take(64).collect::<String>().trim_end().to_string()
}

/// What a replay's header says, for grouping and listing: its map and a runner made of it.
pub(crate) fn read_runner(path: &Path, colour: [u8; 3]) -> Option<(String, RaceRunner)> {
    let h = srl_runner::replay::file::read_replay(path).ok()?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let name = srl_runner::demo::to_replay::player_name(path).map(|n| clean_name(&n)).filter(|n| !n.is_empty());
    let name = name.unwrap_or_else(|| clean_name(&stem));
    let source = match crate::sourcejump::run_of(path) {
        Some(id) => format!("SourceJump run {id}"),
        // Made here: from the file its info file names (a demo made into a
        // replay without a player's name has none).
        None if h.converted => {
            srl_runner::demo::to_replay::made_from(path).map_or_else(|| "from a demo".into(), |f| format!("from {f}"))
        }
        None => "replay".into(),
    };
    let t = h.time as f64;
    let time = if t >= 60.0 { format!("{}:{:06.3}", (t / 60.0) as u64, t % 60.0) } else { format!("{t:.3} s") };
    let runner = RaceRunner {
        path: path.to_path_buf(),
        colour,
        offset_ms: 0.0,
        name,
        renamed: false,
        line: format!("{time} · {source}"),
        lined: None,
    };
    Some((h.map, runner))
}

impl RaceRunner {
    /// A saved runner whose file can't be read now.
    pub(crate) fn missing(path: &Path) -> RaceRunner {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        RaceRunner {
            path: path.to_path_buf(),
            colour: COLOURS[0],
            offset_ms: 0.0,
            name,
            renamed: false,
            line: "can't read it".into(),
            lined: None,
        }
    }
}

impl Item {
    pub(crate) fn is_race(&self) -> bool {
        self.race.len() > 1
    }

    /// The runners in the job's order: the followed one first, then the others as listed.
    pub(crate) fn job_order(&self) -> Vec<usize> {
        std::iter::once(self.followed).chain((0..self.race.len()).filter(|&k| k != self.followed)).collect()
    }

    /// The job file's `replays`, in the job's order.
    pub(crate) fn replays_json(&self) -> serde_json::Value {
        let list: Vec<serde_json::Value> = self
            .job_order()
            .into_iter()
            .map(|k| {
                let r = &self.race[k];
                let [red, green, blue] = r.colour;
                serde_json::json!({ "file": r.path, "offset": (r.offset_ms * 10.0).round() / 10.0,
                    "colour": format!("#{red:02x}{green:02x}{blue:02x}"), "name": r.name })
            })
            .collect();
        list.into()
    }

    /// A runner's place in the race's list as the job's (`replays`, from 0); None: the followed one.
    pub(crate) fn job_place(&self, list: Option<usize>) -> Option<usize> {
        let k = list?;
        self.job_order().iter().position(|&j| j == k)
    }

    /// The job's place back as the list's.
    pub(crate) fn list_place(&self, job: Option<usize>) -> Option<usize> {
        job.and_then(|k| self.job_order().get(k).copied())
    }

    /// Camera keys as the job has them: whom each follows by the job's place (the app keeps the list's).
    pub(crate) fn job_camera(&self, c: &srl_runner::camera::Camera) -> srl_runner::camera::Camera {
        let mut c = c.clone();
        for k in &mut c.keys {
            k.follow = if self.is_race() { self.job_place(k.follow) } else { None };
        }
        c
    }

    /// The gap overlay's runner (the list's place from 1; 0 the leader) as the job's.
    pub(crate) fn job_against(&self, list: usize) -> usize {
        list.checked_sub(1).and_then(|k| self.job_place(Some(k))).map_or(0, |j| j + 1)
    }

    /// Runner `k` left the list: keys following it follow the followed one, the later ones move up.
    fn forget_runner(&mut self, k: usize) {
        for path in &mut self.paths {
            for key in &mut path.keys.camera.keys {
                key.follow = match key.follow {
                    Some(f) if f == k => None,
                    Some(f) if f > k => Some(f - 1),
                    f => f,
                };
            }
        }
    }

    /// The followed runner changed, or who is in it: its file, name and line-up follow.
    pub(crate) fn race_changed(&mut self) {
        self.followed = self.followed.min(self.race.len().saturating_sub(1));
        if let Some(r) = self.race.get(self.followed) {
            self.path = r.path.clone();
        }
        for r in &mut self.race {
            r.lined = None;
        }
        if !self.is_race() {
            // One left: a row of that replay alone.
            self.name = self.race.first().map(|r| r.name.clone()).unwrap_or_default();
            self.race.clear();
            self.followed = 0;
        } else {
            self.name = race_name(&self.race);
        }
        self.output = None;
        self.state = super::State::Checking;
    }
}

fn race_name(race: &[RaceRunner]) -> String {
    format!("Race of {}", race.len())
}

/// Each runner lined up as the render will (on a thread: it reads every replay), kept on the row.
pub(crate) fn line_up(weak: Weak<AppWindow>, it: &Item) {
    if !it.is_race() {
        return;
    }
    let (id, order, map) = (it.id, it.job_order(), it.map.clone());
    let runners: Vec<Runner> = order.iter().map(|&k| Runner::new(it.race[k].path.clone())).collect();
    let files: Vec<PathBuf> = it.race.iter().map(|r| r.path.clone()).collect();
    crate::race_start::fetch(&weak, &map);
    let start = crate::race_start::get(&map).map(|(s, _)| s).unwrap_or_default();
    std::thread::spawn(move || {
        let lined = srl_runner::replay::race::lined(&map, &runners, srl_runner::replay::race::GHOST_ALPHA, &start)
            .map(|(l, _)| l);
        let _ = slint::invoke_from_event_loop(move || {
            APP.with(|a| {
                let mut a = a.borrow_mut();
                // Still the same runners in the same order (else a newer line-up is on its way).
                let Some(it) = a.items.iter_mut().find(|it| it.id == id) else { return };
                if it.job_order() != order || it.race.iter().map(|r| &r.path).ne(files.iter()) {
                    return;
                }
                if let Ok(l) = lined {
                    for (k, l) in order.iter().zip(l) {
                        it.race[*k].lined = Some(l);
                    }
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
                crate::editor::camera::race_changed(&ui);
            }
        });
    });
}

/// How a runner was lined up, for a line of its own in the queue, and whether it's worth a look
/// ("" a shavit run on its own timer, or not known yet).
fn lined_by(r: &RaceRunner) -> (String, bool) {
    let Some(l) = &r.lined else { return Default::default() };
    let far = |off: f64| if off > FAR { format!(", {off:.0} u off") } else { String::new() };
    let warn = |off: f64| off > FAR;
    match &l.by {
        LinedBy::Timer => Default::default(),
        LinedBy::Zone => ("Starts at the start zone".into(), false),
        LinedBy::Line { off } => (format!("Starts at your start line{}", far(*off)), warn(*off)),
        LinedBy::Place { off, .. } => (format!("Starts by place{}", far(*off)), warn(*off)),
        LinedBy::FirstFrame => ("Not lined up: drag its lane".into(), true),
    }
}

/// Passing this far (units) from the start point: likely another route, worth a look.
const FAR: f64 = 256.0;

/// The rows the queue shows under a race row.
pub(crate) fn rows(it: &Item) -> Vec<RaceRunnerRow> {
    it.race
        .iter()
        .enumerate()
        .map(|(k, r)| {
            let [red, green, blue] = r.colour;
            let lined = lined_by(r);
            RaceRunnerRow {
                name: r.name.clone().into(),
                line: r.line.clone().into(),
                lined: lined.0.into(),
                lined_warn: lined.1,
                colour: slint::Color::from_rgb_u8(red, green, blue),
                followed: k == it.followed,
                nudged: r.offset_ms != 0.0,
            }
        })
        .collect()
}

/// A change to row `i`'s race: `f` edits it, then it is checked again.
fn edit(weak: &Weak<AppWindow>, i: usize, f: impl FnOnce(&mut Item) -> bool) {
    let id = APP.with(|a| {
        let mut a = a.borrow_mut();
        let it = a.items.get_mut(i).filter(|it| it.is_race() && it.state != super::State::Rendering)?;
        f(it).then_some(it.id)
    });
    let Some(id) = id else { return };
    if let Some(ui) = weak.upgrade() {
        crate::editor::camera::close_page_of(&ui, id);
    }
    check_items(weak.clone(), vec![id]);
}

pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_race_follow({
        let weak = weak.clone();
        move |i, k| {
            edit(&weak, i as usize, |it| {
                let k = k as usize;
                if k >= it.race.len() || k == it.followed {
                    return false;
                }
                it.followed = k;
                it.race_changed();
                true
            })
        }
    });
    ui.state().on_race_remove({
        let weak = weak.clone();
        move |i, k| {
            edit(&weak, i as usize, |it| {
                let k = k as usize;
                if k >= it.race.len() {
                    return false;
                }
                it.race.remove(k);
                it.forget_runner(k);
                if it.followed > k {
                    it.followed -= 1;
                }
                it.race_changed();
                true
            })
        }
    });
    ui.state().on_race_colour({
        let weak = weak.clone();
        move |i, k| {
            APP.with(|a| {
                if let Some(r) = a.borrow_mut().items.get_mut(i as usize).and_then(|it| it.race.get_mut(k as usize)) {
                    let at = COLOURS.iter().position(|c| *c == r.colour).map_or(0, |c| c + 1);
                    r.colour = COLOURS[at % COLOURS.len()];
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
                crate::editor::camera::race_changed(&ui);
            }
        }
    });
    ui.state().on_race_rename({
        let weak = weak.clone();
        move |i, k, name| {
            let name = clean_name(&name);
            let changed = APP.with(|a| {
                let mut a = a.borrow_mut();
                let r = a.items.get_mut(i as usize).and_then(|it| it.race.get_mut(k as usize))?;
                (!name.is_empty() && r.name != name).then(|| (r.name, r.renamed) = (name, true))
            });
            if let (Some(()), Some(ui)) = (changed, weak.upgrade()) {
                refresh(&ui);
                crate::editor::camera::race_changed(&ui);
            }
        }
    });
    ui.state().on_race_add({
        let weak = weak.clone();
        move |i| {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .set_title("Add a run to the race")
                    .add_filter("Replays", &["replay"])
                    .set_directory(crate::lab_dir().join("data"))
                    .pick_files()
                    .unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || add_runs(&weak, i as usize, picked));
            });
        }
    });
}

/// Replays added to row `i`'s race: those of its map, up to the most that run together.
pub(crate) fn add_runs(weak: &Weak<AppWindow>, i: usize, paths: Vec<PathBuf>) {
    let mut said = vec![];
    edit(weak, i, |it| {
        let before = it.race.len();
        for p in &paths {
            let Some((map, mut r)) = read_runner(p, COLOURS[0]) else {
                said.push(format!("{} isn't a replay", p.display()));
                continue;
            };
            if !map.eq_ignore_ascii_case(&it.map) {
                said.push(format!("{} is on {map}, not {}", r.name, it.map));
            } else if it.race.len() >= MAX_RUNNERS {
                said.push(format!("Up to {MAX_RUNNERS} runs race together"));
                break;
            } else if !it.race.iter().any(|o| o.path == *p) {
                r.colour = least_used(it.race.iter().map(|o| o.colour));
                it.race.push(r);
            }
        }
        let added = it.race.len() > before;
        if added {
            it.race_changed();
        }
        added
    });
    if let (Some(ui), false) = (weak.upgrade(), said.is_empty()) {
        crate::toast::toast_for(&ui, &said.join(" · "), 5000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::new_item;

    /// A new race row of these runners (the first followed).
    pub(crate) fn new_race(id: u64, race: Vec<RaceRunner>, over: crate::Settings) -> Item {
        let mut it = new_item(id, race[0].path.clone(), over);
        it.name = race_name(&race);
        it.race = race;
        it
    }

    fn runner(name: &str, offset_ms: f64) -> RaceRunner {
        RaceRunner {
            path: format!("/data/{name}.replay").into(),
            colour: COLOURS[0],
            offset_ms,
            name: name.into(),
            renamed: false,
            line: String::new(),
            lined: None,
        }
    }

    #[test]
    fn the_followed_runner_goes_first_in_the_job() {
        let mut it = new_race(
            1,
            vec![runner("a", 0.0), runner("b", -40.0), runner("c", 120.0)],
            crate::settings::default_settings(),
        );
        it.followed = 1;
        it.race_changed();
        assert_eq!(it.job_order(), vec![1, 0, 2]);
        assert_eq!(it.path, std::path::Path::new("/data/b.replay"));
        let j = it.replays_json();
        assert_eq!(j[0]["offset"], -40.0);
        assert_eq!(j[0]["file"], "/data/b.replay");
        assert_eq!(j[2]["offset"], 120.0);
        assert_eq!(j[1]["colour"], "#ff4646");
        // Whom shots follow and the gap's runner: the list's places in the app, the job's in the job.
        let keys = srl_runner::camera::Camera::from_json(&serde_json::json!([
            {"t": 0, "preset": "chase"}, {"t": 1, "preset": "chase", "follow": 1}, {"t": 2, "preset": "chase", "follow": 3}
        ]))
        .unwrap();
        let follows: Vec<Option<usize>> = it.job_camera(&keys).keys.iter().map(|k| k.follow).collect();
        assert_eq!(follows, vec![None, Some(1), Some(2)]);
        assert_eq!((it.job_against(0), it.job_against(2), it.list_place(Some(1))), (0, 1, Some(0)));
    }

    #[test]
    fn one_runner_left_is_a_row_of_its_own() {
        let mut it = new_race(1, vec![runner("a", 0.0), runner("b", 0.0)], crate::settings::default_settings());
        it.race.remove(0);
        it.race_changed();
        assert!(!it.is_race() && it.race.is_empty());
        assert_eq!((it.name.as_str(), it.path.to_str()), ("b", Some("/data/b.replay")));
    }
}
