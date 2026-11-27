// Momentum runs from the web and the game's own replay folders: a map's leaderboard over the queue, a picked run downloaded into data/momentum/ and queued. Local only.

pub(crate) mod api;
mod folders;
pub(crate) use folders::describe;

use crate::queue::add_paths;
use crate::toast::toast;
use crate::{lab_dir, AppWindow, MomRow, StateOf};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashSet;

/// The leaderboard open over the queue.
struct Open {
    map: api::Map,
    board: usize,
    runs: Vec<api::Run>,
    total: usize,
    added: HashSet<String>,
    getting: Option<String>,
    /// Counts requests, so an answer to an older one (another map, board) is dropped.
    gen: u64,
    busy: bool,
    status: Option<(String, bool)>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn next_gen() -> u64 {
    GEN.with(|g| {
        g.set(g.get() + 1);
        g.get()
    })
}

/// 45.735 s, 2:18.885.
pub(crate) fn fmt_time(t: f64) -> String {
    if t >= 60.0 {
        format!("{}:{:06.3}", (t / 60.0) as u64, t % 60.0)
    } else {
        format!("{t:.3} s")
    }
}

pub(crate) fn board_name(b: api::Board) -> String {
    format!("{} · {}", api::gamemode_name(b.gamemode), api::style_name(b.style))
}

/// Puts the open leaderboard on screen.
fn show(ui: &AppWindow) {
    OPEN.with(|o| {
        let o = o.borrow();
        let st = ui.state();
        let Some(o) = o.as_ref() else {
            st.set_mom_open(false);
            return;
        };
        st.set_mom_open(true);
        st.set_mom_map(o.map.name.clone().into());
        st.set_mom_boards(o.map.boards.len() as i32);
        st.set_mom_board(o.map.boards.get(o.board).map(|&b| board_name(b)).unwrap_or_default().into());
        let rows: Vec<MomRow> = o
            .runs
            .iter()
            .map(|r| MomRow {
                rank: format!("{}", r.rank).into(),
                player: r.player.clone().into(),
                time: fmt_time(r.time).into(),
                state: if o.getting.as_deref() == Some(&r.hash) {
                    1
                } else if o.added.contains(&r.hash) {
                    2
                } else {
                    0
                },
            })
            .collect();
        st.set_mom_rows(ModelRc::new(VecModel::from(rows)));
        st.set_mom_more(!o.busy && o.runs.len() < o.total);
        st.set_mom_busy(o.busy);
        let (status, error) = match &o.status {
            Some((s, e)) => (s.clone(), *e),
            None if o.busy => ("Getting the leaderboard…".into(), false),
            None if o.map.boards.is_empty() => ("No leaderboards on this map yet".into(), false),
            None if o.total == 0 => ("No runs on this leaderboard yet".into(), false),
            None => (format!("{} runs · click one to add it", o.total), false),
        };
        st.set_mom_status(status.into());
        st.set_mom_error(error);
    });
}

/// Gets a page of the open board's runs (from the start when `fresh`).
fn load_page(weak: Weak<AppWindow>, fresh: bool) {
    let Some((id, board, skip, gen)) = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let o = o.as_mut()?;
        let board = *o.map.boards.get(o.board)?;
        if fresh {
            o.runs.clear();
            o.total = 0;
        }
        o.gen = next_gen();
        o.busy = true;
        o.status = None;
        Some((o.map.id, board, o.runs.len(), o.gen))
    }) else {
        return;
    };
    if let Some(ui) = weak.upgrade() {
        show(&ui);
    }
    std::thread::spawn(move || {
        let res = api::leaderboard(id, board, skip);
        let _ = slint::invoke_from_event_loop(move || {
            OPEN.with(|o| {
                let mut o = o.borrow_mut();
                let Some(o) = o.as_mut().filter(|o| o.gen == gen) else { return };
                o.busy = false;
                match res {
                    Ok((runs, total)) => {
                        o.runs.extend(runs);
                        o.total = total;
                    }
                    Err(e) => o.status = Some((e, true)),
                }
            });
            if let Some(ui) = weak.upgrade() {
                show(&ui);
            }
        });
    });
}

/// The run box got a Momentum map: looks it up and opens its leaderboard.
pub(crate) fn look_up(ui: &AppWindow, name: String) {
    let weak = ui.as_weak();
    ui.state().set_run_busy(true);
    ui.state().set_run_error(false);
    ui.state().set_run_status(format!("Looking up {name} on Momentum's site…").into());
    std::thread::spawn(move || {
        let res = api::map(&name);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.state().set_run_busy(false);
            let map = match res {
                Ok(Some(m)) => m,
                Ok(None) => {
                    ui.state().set_run_error(true);
                    ui.state().set_run_status(
                        format!("Momentum has no map {name}, and it isn't a SourceJump run ID or link").into(),
                    );
                    return;
                }
                Err(e) => {
                    ui.state().set_run_error(true);
                    ui.state().set_run_status(e.into());
                    return;
                }
            };
            ui.state().set_run_status("".into());
            ui.state().set_run_input("".into());
            // Bhop · Normal first when there is one, as Momentum's site does for bhop maps.
            let board = map.boards.iter().position(|b| b.style == 0).unwrap_or(0);
            OPEN.with(|o| {
                *o.borrow_mut() = Some(Open {
                    map,
                    board,
                    runs: vec![],
                    total: 0,
                    added: HashSet::new(),
                    getting: None,
                    gen: 0,
                    busy: false,
                    status: None,
                })
            });
            load_page(weak.clone(), true);
        });
    });
}

/// File name for a run: <map>-<player>-<hash start>.mtv, only safe characters.
fn run_file(map: &str, player: &str, hash: &str) -> String {
    let p: String = player.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).take(32).collect();
    let p = if p.is_empty() { "player".to_string() } else { p };
    format!("{map}-{p}-{}.mtv", &hash[..8])
}

/// Downloads run i of the open leaderboard into data/momentum/ and queues it.
fn add(weak: Weak<AppWindow>, i: usize) {
    let Some((map, board, run)) = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let o = o.as_mut()?;
        if o.getting.is_some() {
            return None;
        }
        let run = o.runs.get(i)?.clone();
        o.getting = Some(run.hash.clone());
        o.status = Some((format!("Getting {}'s run…", run.player), false));
        Some((o.map.name.clone(), *o.map.boards.get(o.board)?, run))
    }) else {
        return;
    };
    if let Some(ui) = weak.upgrade() {
        show(&ui);
    }
    std::thread::spawn(move || {
        let dir = lab_dir().join("data").join("momentum");
        let name = run_file(&map, &run.player, &run.hash);
        let want = crate::maps::Expect { size: None, sha1: Some(&run.hash), magic: b"MMTV" };
        let res = crate::maps::download_file(&api::run_url(&run.hash), &dir, &name, &want, |_| {});
        if let Ok(p) = &res {
            folders::write_info(p, &map, board, &run);
        }
        let _ = slint::invoke_from_event_loop(move || {
            let ok = res.is_ok();
            OPEN.with(|o| {
                if let Some(o) = o.borrow_mut().as_mut() {
                    o.getting = None;
                    o.status = match &res {
                        Ok(_) => {
                            o.added.insert(run.hash.clone());
                            None
                        }
                        Err(e) => Some((format!("Couldn't get the run: {e}"), true)),
                    };
                }
            });
            let Some(ui) = weak.upgrade() else { return };
            show(&ui);
            if let (true, Ok(p)) = (ok, res) {
                // Back to the queue, where the run's row (and a missing map's
                // Download) shows; the map stays in the box to pick another.
                OPEN.with(|o| *o.borrow_mut() = None);
                ui.state().set_run_input(map.clone().into());
                show(&ui);
                add_paths(weak.clone(), vec![p]);
                toast(&ui, &format!("Added {}'s run on {map}", run.player));
            }
        });
    });
}

fn step_board(weak: Weak<AppWindow>, d: i32) {
    let changed = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut() else { return false };
        let n = o.map.boards.len() as i32;
        if n < 2 {
            return false;
        }
        o.board = (o.board as i32 + d).rem_euclid(n) as usize;
        true
    });
    if changed {
        load_page(weak, true);
    }
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let st = ui.state();
    let weak = ui.as_weak();
    st.on_mom_board_step({
        let weak = weak.clone();
        move |d| step_board(weak.clone(), d)
    });
    st.on_mom_add({
        let weak = weak.clone();
        move |i| add(weak.clone(), i.max(0) as usize)
    });
    st.on_mom_more_rows({
        let weak = weak.clone();
        move || load_page(weak.clone(), false)
    });
    st.on_mom_close({
        let weak = weak.clone();
        move || {
            OPEN.with(|o| *o.borrow_mut() = None);
            if let Some(ui) = weak.upgrade() {
                show(&ui);
            }
        }
    });
    st.on_mom_open_folder({
        let weak = weak.clone();
        move |which| {
            let Some(ui) = weak.upgrade() else { return };
            if let Err(e) = folders::open(which == 1) {
                toast(&ui, &e);
            }
        }
    });
    st.set_mom_installed(folders::momtv().is_some());
}

/// Run i's state on screen, for the test script (rows).
pub(crate) fn rows_text() -> Vec<String> {
    OPEN.with(|o| {
        let o = o.borrow();
        let Some(o) = o.as_ref() else { return vec![] };
        o.runs.iter().map(|r| format!("#{} {} {} {}", r.rank, r.player, fmt_time(r.time), &r.hash[..8])).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_names() {
        assert_eq!(
            run_file("bhop_space", "little white!", &"e11f1c32".repeat(5)),
            "bhop_space-littlewhite-e11f1c32.mtv"
        );
        assert_eq!(run_file("m", "../..", &"a".repeat(40)), "m-player-aaaaaaaa.mtv");
        assert_eq!(fmt_time(45.735), "45.735 s");
        assert_eq!(fmt_time(138.885), "2:18.885");
    }
}
