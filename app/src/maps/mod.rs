// Missing maps: looked up on their game's site (CS:S on fastdl.me, TF2 in the TF2 map archive, Momentum on its own site), downloaded only on the user's click, one at a time.

use crate::lab_dir;
use crate::queue::refresh;
use crate::queue::App;
use crate::queue::Item;
use crate::queue::State;
use crate::queue::APP;
use crate::runner::check_items;
use crate::AppWindow;
use slint::Weak;
use srl_runner::game::profile::{MapSite, Profile};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
mod fastdl;
mod momentum;
mod plain;
mod tf2_archive;
pub(crate) use fastdl::{agent, fmt_size, valid_name};
pub(crate) use plain::{download as download_file, Expect};

/// A map found on its game's site, with what downloading it needs.
#[derive(Clone)]
pub(crate) enum Listing {
    Fastdl(fastdl::Entry),
    Tf2Archive(tf2_archive::Entry),
    Momentum(momentum::Entry),
}

impl Listing {
    /// The bytes that come over the network.
    fn size(&self) -> u64 {
        match self {
            Listing::Fastdl(e) => e.size_bz2,
            Listing::Tf2Archive(e) => e.size,
            Listing::Momentum(e) => e.size,
        }
    }
}

/// Where a missing map stands with its game's site.
#[derive(Clone)]
pub(crate) enum MapState {
    Looking,
    Offer(Listing),
    NotListed,
    ListError(String),
    Queued(Listing),
    Downloading(Listing, f32),
    Failed(Listing, String),
    Done,
}

/// The maps table's key: a map belongs to one game.
pub(crate) type MapKey = (&'static str, String);

fn key(game: &'static Profile, map: &str) -> MapKey {
    (game.folder, map.to_string())
}

/// Where a game's maps are looked up, for messages.
fn site(game: &Profile) -> &'static str {
    match game.map_site {
        MapSite::Fastdl => "fastdl.me",
        MapSite::Tf2Archive => "the TF2 map archive",
        MapSite::Momentum => "Momentum's site",
        MapSite::None => "a map site",
    }
}

/// Our game folder's maps (where the runner looks first).
fn maps_dir(lab: &Path, game: &Profile) -> PathBuf {
    lab.join(game.lab_folder).join(game.folder).join("maps")
}

fn lookup(lab: &Path, game: &Profile, map: &str) -> Result<Option<Listing>, String> {
    match game.map_site {
        MapSite::Fastdl => Ok(fastdl::lookup(lab, map)?.map(Listing::Fastdl)),
        MapSite::Tf2Archive => Ok(tf2_archive::lookup(map)?.map(Listing::Tf2Archive)),
        MapSite::Momentum => Ok(momentum::lookup(map)?.map(Listing::Momentum)),
        MapSite::None => Ok(None),
    }
}

fn download(dir: &Path, map: &str, l: &Listing, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    match l {
        Listing::Fastdl(e) => fastdl::download(dir, map, e, progress),
        Listing::Tf2Archive(e) => tf2_archive::download(dir, map, e, progress),
        Listing::Momentum(e) => momentum::download(dir, map, e, progress),
    }
}

pub(crate) fn set_map(weak: &Weak<AppWindow>, k: &MapKey, st: MapState) {
    APP.with(|a| {
        a.borrow_mut().maps.insert(k.clone(), st);
    });
    if let Some(ui) = weak.upgrade() {
        refresh(&ui);
    }
}

/// Finds a missing map on its game's site (fastdl.me's list is cached for a day).
pub(crate) fn look_up_map(weak: Weak<AppWindow>, game: &'static Profile, map: String) {
    let k = key(game, &map);
    let busy = APP.with(|a| {
        let mut a = a.borrow_mut();
        let busy = matches!(
            a.maps.get(&k),
            Some(MapState::Looking | MapState::Offer(_) | MapState::Queued(_) | MapState::Downloading(..))
        );
        if !busy {
            a.maps.insert(k.clone(), MapState::Looking);
        }
        busy
    });
    if busy {
        return;
    }
    std::thread::spawn(move || {
        let st = match lookup(&lab_dir(), game, &map) {
            Ok(Some(l)) => MapState::Offer(l),
            Ok(None) => MapState::NotListed,
            Err(e) => MapState::ListError(e),
        };
        let _ = slint::invoke_from_event_loop(move || set_map(&weak, &k, st));
    });
}

/// Checks again every queue item that waits for this map.
pub(crate) fn recheck_map(weak: Weak<AppWindow>, k: &MapKey) {
    let ids: Vec<u64> = APP.with(|a| {
        a.borrow()
            .items
            .iter()
            .filter(|it| it.game.folder == k.0 && it.missing_map.as_deref() == Some(k.1.as_str()))
            .map(|it| it.id)
            .collect()
    });
    check_items(weak, ids);
}

/// The download queue: one thread, one map at a time.
pub(crate) fn downloader(weak: Weak<AppWindow>) -> mpsc::Sender<(&'static Profile, String, Listing)> {
    let (tx, rx) = mpsc::channel::<(&'static Profile, String, Listing)>();
    std::thread::spawn(move || {
        let lab = lab_dir();
        for (game, map, l) in rx {
            let k = key(game, &map);
            let post = |st: MapState| {
                let (weak, k) = (weak.clone(), k.clone());
                let _ = slint::invoke_from_event_loop(move || set_map(&weak, &k, st));
            };
            post(MapState::Downloading(l.clone(), 0.0));
            let mut last = std::time::Instant::now();
            let res = download(&maps_dir(&lab, game), &map, &l, |n| {
                if last.elapsed() >= std::time::Duration::from_millis(100) {
                    last = std::time::Instant::now();
                    post(MapState::Downloading(l.clone(), (n as f32 / l.size().max(1) as f32).min(1.0)));
                }
            });
            match res {
                Ok(_) => {
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        set_map(&weak, &k, MapState::Done);
                        recheck_map(weak.clone(), &k);
                    });
                }
                Err(err) => post(MapState::Failed(l.clone(), err)),
            }
        }
    });
    tx
}

/// What a queue row shows about its missing map: (note, button, progress or
/// -1).
pub(crate) fn map_row(a: &App, it: &Item) -> (String, String, f32) {
    let none = (String::new(), String::new(), -1.0);
    let (Some(m), State::Failed) = (&it.missing_map, &it.state) else { return none };
    let site = site(it.game);
    match a.maps.get(&key(it.game, m)) {
        None | Some(MapState::Looking) => (format!("Looking for it on {site}…"), String::new(), -1.0),
        Some(MapState::Offer(l)) => (format!("On {site} · {}", fmt_size(l.size())), "Download".into(), -1.0),
        Some(MapState::NotListed) => {
            let dir = Path::new(it.game.lab_folder).join(it.game.folder).join("maps");
            let not_on = if it.game.map_site == MapSite::None {
                format!("No map site for {} yet", it.game.name)
            } else {
                format!("Not on {site}")
            };
            (format!("{not_on}. Put {m}.bsp in {}.", dir.display()), "Check again".into(), -1.0)
        }
        Some(MapState::ListError(err)) => (format!("Couldn't reach {site}: {err}"), "Try again".into(), -1.0),
        Some(MapState::Queued(l)) => {
            (format!("Waiting for another download · {}", fmt_size(l.size())), String::new(), 0.0)
        }
        Some(MapState::Downloading(l, f)) => {
            (format!("Downloading from {site} · {:.0} % of {}", f * 100.0, fmt_size(l.size())), String::new(), *f)
        }
        Some(MapState::Failed(_, err)) => (format!("Download failed: {err}"), "Try again".into(), -1.0),
        Some(MapState::Done) => ("Downloaded".into(), "Check again".into(), -1.0),
    }
}

/// The button on a row with a missing map.
pub(crate) fn map_action(weak: Weak<AppWindow>, i: usize) {
    let Some((game, map)) =
        APP.with(|a| a.borrow().items.get(i).and_then(|it| Some((it.game, it.missing_map.clone()?))))
    else {
        return;
    };
    let k = key(game, &map);
    let st = APP.with(|a| a.borrow().maps.get(&k).cloned());
    match st {
        Some(MapState::Offer(l)) | Some(MapState::Failed(l, _)) => {
            let tx = APP.with(|a| {
                let mut a = a.borrow_mut();
                a.maps.insert(k.clone(), MapState::Queued(l.clone()));
                if a.downloads.is_none() {
                    a.downloads = Some(downloader(weak.clone()));
                }
                a.downloads.clone().unwrap()
            });
            let _ = tx.send((game, map, l));
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
        Some(MapState::ListError(_)) => {
            APP.with(|a| {
                a.borrow_mut().maps.remove(&k);
            });
            look_up_map(weak.clone(), game, map);
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
        Some(MapState::NotListed) | Some(MapState::Done) => recheck_map(weak, &k),
        _ => {}
    }
}
