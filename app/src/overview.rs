// The clip card's timeline for any file: who played when and speed, read on a thread; picking whom to follow and the part to render.

use crate::queue::refresh;
use crate::queue::Item;
use crate::queue::APP;
use crate::AppWindow;
use crate::Lane as UiLane;
use crate::Span as UiSpan;
use crate::StateOf;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use srl_runner::overview::{Lane, Overview, Source, Span};
use std::sync::Arc;

/// Whom a SourceTV render follows: what the job's `player` gets, and their name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Follow {
    pub(crate) key: String,
    pub(crate) name: String,
}

/// An item's overview.
#[derive(Clone)]
pub(crate) enum Look {
    None,
    Reading,
    Ready(Arc<Overview>),
    Failed(String),
}

/// Reads the file's overview on a thread, once per item. Nothing to stop: no
/// game is involved and it takes seconds; a removed item's result is dropped.
pub(crate) fn read(weak: Weak<AppWindow>, it: &mut Item) {
    if !matches!(it.look, Look::None) {
        return;
    }
    it.look = Look::Reading;
    let (id, path) = (it.id, it.path.clone());
    std::thread::spawn(move || {
        let res = Overview::read(&path);
        let _ = slint::invoke_from_event_loop(move || {
            APP.with(|a| {
                if let Some(it) = a.borrow_mut().items.iter_mut().find(|it| it.id == id) {
                    it.look = match res {
                        Ok(ov) => Look::Ready(Arc::new(ov)),
                        Err(e) => Look::Failed(e),
                    };
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        });
    });
}

/// The lanes the card shows: for SourceTV, its own camera (follow no one) first.
fn lanes(ov: &Overview) -> Vec<Option<&Lane>> {
    let camera = (ov.source == Source::SourceTv).then_some(None);
    camera.into_iter().chain(ov.lanes.iter().map(Some)).collect()
}

/// The item's units (seconds for a replay, ticks for a demo) per tick.
fn unit(it: &Item, ov: &Overview) -> f64 {
    if it.ticks {
        1.0
    } else {
        1.0 / ov.tickrate
    }
}

/// Spans (ticks) within the view (item units), joined where closer than about a pixel.
fn visible(spans: &[Span], unit: f64, view: (f64, f64)) -> ModelRc<UiSpan> {
    let px = (view.1 - view.0) / 1200.0;
    let mut out: Vec<UiSpan> = vec![];
    for &(s, e) in spans {
        let (s, e) = ((s as f64 * unit).max(view.0), (e as f64 * unit).min(view.1));
        if s > e {
            continue;
        }
        match out.last_mut() {
            Some(l) if s - (l.end as f64) < px => l.end = e as f32,
            _ => out.push(UiSpan { start: s as f32, end: e as f32 }),
        }
    }
    ModelRc::new(VecModel::from(out))
}

/// The speed strip over the view: per column a share of its top (u/s); -1 where unknown.
fn speed_columns(lane: &Lane, step: i32, unit: f64, view: (f64, f64)) -> (Vec<f32>, f64) {
    const COLUMNS: usize = 400;
    let dv = (view.1 - view.0) / COLUMNS as f64;
    let at = |v: f64| ((v / unit) as i64 / step as i64).max(0) as usize;
    let cols: Vec<Option<f64>> = (0..COLUMNS)
        .map(|c| {
            let (a, b) = (at(view.0 + c as f64 * dv), at(view.0 + (c + 1) as f64 * dv));
            let known: Vec<f64> =
                lane.speed.get(a..=b.max(a)).unwrap_or(&[]).iter().filter(|v| !v.is_nan()).map(|&v| v as f64).collect();
            (!known.is_empty()).then(|| known.iter().sum::<f64>() / known.len() as f64)
        })
        .collect();
    let top = cols.iter().flatten().fold(0.0_f64, |m, &v| m.max(v));
    if top < 1.0 {
        return (vec![], 0.0);
    }
    (cols.iter().map(|v| v.map_or(-1.0, |v| (v / top) as f32)).collect(), top)
}

/// Shows the selected item's overview (refresh calls this).
pub(crate) fn show(ui: &AppWindow, it: Option<&Item>) {
    let s = ui.state();
    let look = it.map_or(Look::None, |it| it.look.clone());
    // Still being checked: the timeline is read next, so it's all one wait.
    let checking = it.is_some_and(|it| it.state == crate::queue::State::Checking);
    s.set_lanes_state(match look {
        _ if checking => 1,
        Look::None => 0,
        Look::Reading => 1,
        Look::Ready(_) => 2,
        Look::Failed(_) => 3,
    });
    let (mut rows, mut note, mut warn, mut speed) = (vec![], String::new(), String::new(), (vec![], 0.0));
    let mut unread = false;
    match (&look, it) {
        _ if checking => note = "Reading the file…".into(),
        (Look::Reading, _) => note = "Reading who plays when in this file…".into(),
        (Look::Failed(e), _) => warn = format!("Couldn't read the file's timeline: {e}"),
        (Look::Ready(ov), Some(it)) => {
            let u = unit(it, ov);
            let key = it.follow.as_ref().map(|f| f.key.as_str());
            let sourcetv = ov.source == Source::SourceTv;
            for lane in lanes(ov) {
                rows.push(match lane {
                    None => UiLane {
                        name: "SourceTV camera".into(),
                        followed: key.is_none(),
                        alive: visible(&[(0, ov.ticks)], u, it.view),
                        moving: visible(&[], u, it.view),
                    },
                    Some(l) => UiLane {
                        name: l.name.clone().into(),
                        followed: !sourcetv || key.is_some() && l.follow.as_deref() == key,
                        alive: visible(&l.alive, u, it.view),
                        moving: visible(&l.moving, u, it.view),
                    },
                });
            }
            let followed = it.follow.as_ref().and_then(|f| ov.lanes.iter().find(|l| l.follow.as_ref() == Some(&f.key)));
            note = match ov.source {
                Source::SourceTv => {
                    let who = match &it.follow {
                        Some(f) => format!("Following {}.", f.name),
                        None => "SourceTV's own camera.".into(),
                    };
                    let idle = match ov.idle {
                        0 => String::new(),
                        1 => " One other only connected or watched.".into(),
                        n => format!(" {n} others only connected or watched."),
                    };
                    format!("{who} Click a name to follow them; click or drag on their line to take that part.{idle}")
                }
                Source::Demo if ov.spectated => format!(
                    "{} was watching others; the video shows what they saw. Click or drag on the line to take that part.",
                    ov.lanes[0].name
                ),
                Source::Demo => "The recorder's view. Click or drag on the line to take that part.".into(),
                Source::Replay => "Click or drag on the line to take that part.".into(),
            };
            if let Some(l) = followed {
                warn = ov.follow_warning(l, it.start.round() as i32, it.end.round() as i32).unwrap_or_default();
            } else if sourcetv {
                // Not refused (the director's camera can be wanted), but SourceTV's own camera
                // often sits still, or inside the map, for minutes.
                warn = "Following no one: SourceTV's own camera can be anywhere, even inside the map.".into();
            }
            if warn.is_empty() {
                let parts = unread_parts(&ov.unread, it.start, it.end);
                if !parts.is_empty() {
                    (warn, unread) = (format!("Speed, keys and timer stop at {parts}"), true);
                }
            }
            // Speed of whom the video shows: the followed player, or the one player.
            let shown = if sourcetv { followed } else { ov.lanes.first() };
            if let Some(l) = shown {
                speed = speed_columns(l, ov.speed_step, u, it.view);
            }
        }
        _ => {}
    }
    s.set_lanes(ModelRc::new(VecModel::from(rows)));
    s.set_lanes_note(note.into());
    s.set_lanes_warning(warn.into());
    s.set_lanes_warning_unread(unread);
    s.set_speed(ModelRc::new(VecModel::from(speed.0)));
    s.set_speed_top(if speed.1 > 0.0 { format!("{:.0} u/s", speed.1) } else { String::new() }.into());
}

/// A Momentum replay's unread stretches inside seconds `from..to`, as
/// "0:17–0:19, 0:21–0:40" (the info card says what they mean).
fn unread_parts(unread: &[[f64; 2]], from: f64, to: f64) -> String {
    let at = |s: f64| format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32);
    let parts: Vec<String> = unread
        .iter()
        .filter(|[a, b]| *b > from && *a < to)
        .map(|[a, b]| format!("{}–{}", at(*a), at(b.ceil())))
        .collect();
    parts.join(", ")
}

/// The subtitle's part for a SourceTV demo: whose view the video shows.
pub(crate) fn sourcetv_line(follow: &Option<Follow>) -> String {
    match follow {
        Some(f) => format!("SourceTV · following {}", f.name),
        None => "SourceTV · SourceTV's own camera".into(),
    }
}

/// Follow lane `i`'s person (the camera lane: no one). Only SourceTV has anyone to choose.
fn follow(it: &mut Item, ov: &Overview, i: usize) {
    if ov.source != Source::SourceTv {
        return;
    }
    it.follow =
        lanes(ov).get(i).copied().flatten().and_then(|l| Some(Follow { key: l.follow.clone()?, name: l.name.clone() }));
    it.recorder = sourcetv_line(&it.follow);
}

/// Lane `i` was clicked (a == b) or dragged over a..b (item units): follow its
/// person and take that part; a click takes the moving stretch, or else the
/// alive range, under it.
fn pick(it: &mut Item, ov: &Overview, i: usize, a: f64, b: f64) {
    follow(it, ov, i);
    let Some(lane) = lanes(ov).get(i).copied() else { return };
    let u = unit(it, ov);
    let (a, b) = (a.min(b).max(0.0), a.max(b).min(it.length));
    let range = if b > a {
        Some((a, b))
    } else {
        // about 5 pixels either side, so a short stretch can still be hit
        let near = (it.view.1 - it.view.0) / 150.0;
        let under = |spans: &[Span]| {
            spans
                .iter()
                .map(|s| (s.0 as f64 * u, s.1 as f64 * u))
                .filter(|s| s.0 - near <= a && a <= s.1 + near)
                .min_by(|x, y| ((x.0 + x.1) / 2.0 - a).abs().total_cmp(&((y.0 + y.1) / 2.0 - a).abs()))
        };
        lane.and_then(|l| under(&l.moving).or_else(|| under(&l.alive)))
    };
    if let Some((s, e)) = range {
        let snap = |v: f64| if it.ticks { v.round() } else { (v * 100.0).round() / 100.0 };
        (it.start, it.end) = (snap(s), snap(e).min(it.length));
        it.fit_view();
    }
}

/// Connects the overview's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    let with_selected = move |f: &dyn Fn(&mut Item, &Overview)| {
        APP.with(|a| {
            let mut a = a.borrow_mut();
            let Some(i) = a.sel else { return };
            let it = &mut a.items[i];
            if let Look::Ready(ov) = it.look.clone() {
                f(it, &ov);
            }
        });
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    };
    let w = with_selected.clone();
    ui.state().on_lane_follow(move |i| w(&|it, ov| follow(it, ov, i as usize)));
    ui.state().on_lane_pick(move |i, a, b| with_selected(&|it, ov| pick(it, ov, i as usize, a as f64, b as f64)));
}
