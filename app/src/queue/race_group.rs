// Runs of one map in the queue (docs/race.md): they sit together under a heading that offers to race them; a race
// row splits back into a row per run.

use super::{check_items, race, refresh, Item, State, APP};
use crate::AppWindow;
use slint::Weak;
use srl_runner::replay::race::MAX_RUNNERS;
use std::path::{Path, PathBuf};

/// A row that can join a race: a shavit replay (or one made from a demo) once read, not rendering.
fn joins(it: &Item) -> bool {
    it.holds_weapon() && !it.map.is_empty() && it.state != State::Rendering && it.restored.is_none()
}

/// The rows of each map that could race, by the first row of each: (that row, every row of the map).
fn groups(items: &[Item]) -> Vec<(usize, Vec<usize>)> {
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, it) in items.iter().enumerate().filter(|(_, it)| joins(it)) {
        match out.iter_mut().find(|(f, _)| items[*f].map.eq_ignore_ascii_case(&it.map)) {
            Some((_, g)) => g.push(i),
            None => out.push((i, vec![i])),
        }
    }
    // Worth a heading: a lone run beside another run or a race, with room in a race for it.
    out.retain(|(_, g)| {
        let lone = g.iter().filter(|&&i| !items[i].is_race()).count();
        let in_races: usize = g.iter().map(|&i| items[i].race.len()).sum();
        lone >= 1 && g.len() >= 2 && in_races < MAX_RUNNERS * g.iter().filter(|&&i| items[i].is_race()).count().max(1)
    });
    out
}

/// The heading over row `i` and its button ("" none): "bhop_fury · 3 runs", "Race these".
pub(crate) fn heading(items: &[Item], i: usize) -> (String, String) {
    let Some((_, g)) = groups(items).into_iter().find(|(f, _)| *f == i) else { return Default::default() };
    let races = g.iter().filter(|&&k| items[k].is_race()).count();
    let lone = g.len() - races;
    let runs = |n: usize| if n == 1 { "1 run".to_string() } else { format!("{n} runs") };
    match races {
        0 => (format!("{} · {}", items[i].map, runs(lone)), "Race these".into()),
        _ => (format!("{} · a race and {} more", items[i].map, runs(lone)), "Add to the race".into()),
    }
}

/// Where a new row of this file goes: after the last row of its map (a replay's header names it), else last.
pub(crate) fn place_for(items: &[Item], path: &Path) -> usize {
    let header_map = |p: &Path| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("replay"))
            .then(|| srl_runner::replay::file::read_replay(p).ok())
            .flatten()
            .map(|h| h.map)
    };
    let Some(map) = header_map(path) else { return items.len() };
    // A row not checked yet has no map: its header's.
    let of = |it: &Item| if it.map.is_empty() { header_map(&it.path).unwrap_or_default() } else { it.map.clone() };
    items.iter().rposition(|it| it.holds_weapon() && of(it).eq_ignore_ascii_case(&map)).map_or(items.len(), |k| k + 1)
}

/// Races the runs under row `i`'s heading: into the map's first race row, else the first run becomes one. Runs past
/// the most that race together stay as rows; one that can't be read is left as it was.
fn race_group(weak: &Weak<AppWindow>, i: usize) {
    let mut said = vec![];
    let id = APP.with(|a| {
        let mut a = a.borrow_mut();
        let (_, g) = groups(&a.items).into_iter().find(|(f, _)| *f == i)?;
        let target = g.iter().copied().find(|&k| a.items[k].is_race()).unwrap_or(g[0]);
        let mut taken = vec![];
        let mut runners = std::mem::take(&mut a.items[target].race);
        for &k in &g {
            if a.items[k].is_race() && k != target {
                continue;
            }
            if runners.len() >= MAX_RUNNERS {
                said.push(format!("Up to {MAX_RUNNERS} runs race together"));
                break;
            }
            if k == target && !runners.is_empty() {
                continue;
            }
            let path = a.items[k].path.clone();
            if runners.iter().any(|r| r.path == path) {
                taken.push(k);
                continue;
            }
            match race::read_runner(&path, race::COLOURS[0]) {
                Some((_, mut r)) => {
                    r.colour = race::COLOURS
                        .iter()
                        .find(|c| !runners.iter().any(|o| o.colour == **c))
                        .copied()
                        .unwrap_or(race::COLOURS[0]);
                    runners.push(r);
                    if k != target {
                        taken.push(k);
                    }
                }
                None => said.push(format!("{} can't be read", a.items[k].name)),
            }
        }
        let it = &mut a.items[target];
        let id = it.id;
        it.race = runners;
        it.race_changed();
        let sel_id = a.sel.map(|s| a.items[s].id);
        for k in taken.into_iter().rev() {
            a.items.remove(k);
        }
        a.sel =
            sel_id.and_then(|s| a.items.iter().position(|it| it.id == s)).or(a.items.iter().position(|it| it.id == id));
        Some(id)
    });
    let Some(id) = id else { return };
    if let Some(ui) = weak.upgrade() {
        crate::editor::camera::close_page_of(&ui, id);
        if !said.is_empty() {
            crate::toast::toast_for(&ui, &said.join(" · "), 5000);
        }
    }
    check_items(weak.clone(), vec![id]);
}

/// Row `i`'s race back into rows: the followed run keeps the row (its settings and camera paths), the others are
/// added after it.
fn split(weak: &Weak<AppWindow>, i: usize) {
    let (id, rest): (u64, Vec<PathBuf>) = match APP.with(|a| {
        let mut a = a.borrow_mut();
        let it = a.items.get_mut(i).filter(|it| it.is_race() && it.state != State::Rendering)?;
        let rest = it.race.iter().enumerate().filter(|(k, _)| *k != it.followed).map(|(_, r)| r.path.clone()).collect();
        it.race.retain(|r| r.path == it.path);
        it.race_changed();
        Some((it.id, rest))
    }) {
        Some(x) => x,
        None => return,
    };
    if let Some(ui) = weak.upgrade() {
        crate::editor::camera::close_page_of(&ui, id);
        refresh(&ui);
    }
    check_items(weak.clone(), vec![id]);
    super::add_paths(weak.clone(), rest);
}

pub(crate) fn wire(ui: &AppWindow) {
    use crate::StateOf;
    use slint::ComponentHandle;
    let weak = ui.as_weak();
    ui.state().on_race_group({
        let weak = weak.clone();
        move |i| race_group(&weak, i as usize)
    });
    ui.state().on_race_split(move |i| split(&weak, i as usize));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::new_item;

    fn row(id: u64, file: &str, map: &str) -> Item {
        let mut it = new_item(id, format!("/data/{file}").into(), crate::settings::default_settings());
        it.map = map.into();
        it.state = State::Ready;
        it
    }

    #[test]
    fn runs_of_a_map_get_a_heading_on_the_first() {
        let items = vec![
            row(1, "a.replay", "bhop_fury"),
            row(2, "b.replay", "bhop_duster"),
            row(3, "c.replay", "BHOP_FURY"),
            row(4, "d.dem", "bhop_duster"),
        ];
        assert_eq!(heading(&items, 0), ("bhop_fury · 2 runs".to_string(), "Race these".to_string()));
        // One replay and a demo of a map: no race to offer.
        assert_eq!(heading(&items, 1), Default::default());
        assert_eq!(heading(&items, 2), Default::default());
    }

    #[test]
    fn a_race_and_a_run_of_its_map() {
        let mut items = vec![row(1, "a.replay", "bhop_fury"), row(2, "b.replay", "bhop_fury")];
        items[0].race = (0..2).map(|k| race::RaceRunner::missing(Path::new(&format!("/data/r{k}.replay")))).collect();
        assert_eq!(heading(&items, 0).1, "Add to the race");
        // A full race: nothing to offer.
        items[0].race =
            (0..MAX_RUNNERS).map(|k| race::RaceRunner::missing(Path::new(&format!("/data/r{k}.replay")))).collect();
        assert_eq!(heading(&items, 0), Default::default());
    }
}
