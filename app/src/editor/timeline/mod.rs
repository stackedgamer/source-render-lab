// The timeline's edits: selection (Ctrl+click picks more, to link), dragging
// with snapping (and onto other tracks), split and delete, titles, crossfades,
// links, adding, removing and moving tracks. What it shows: rows.rs; copy and
// paste: clipboard.rs; the export range: range.rs.

use super::{edit, live_edit, refresh, settle, show_playhead, EditorOf, ED};
use crate::AppWindow;
use slint::{ComponentHandle, ModelRc};
use srl_editor::edit::{self as ops, snap, Edge};
use srl_editor::project::{ClipId, Project, Title, TrackKind};
use srl_editor::time::Time;

mod clipboard;
mod range;
mod rows;
pub(super) use rows::{reveal_end, show};

/// Snapping reaches this far on screen.
pub(super) const SNAP_PX: f64 = 8.0;
/// A new title's length, and a new crossfade's.
const TITLE_SECS: f64 = 3.0;
const CROSSFADE_SECS: f64 = 1.0;

pub(super) fn wire(ui: &AppWindow) {
    range::wire(ui);
    clipboard::wire(ui);
    ui.editor().set_clips(rows::CLIPS.with(|m| ModelRc::from(m.clone())));
    let weak = ui.as_weak();
    ui.editor().on_select({
        let weak = weak.clone();
        move |id| {
            ED.with(|e| {
                let mut e = e.borrow_mut();
                settle(&mut e);
                e.selected = (id >= 0).then_some(ClipId(id as u32));
                e.picked.clear();
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.editor().on_select_add({
        let weak = weak.clone();
        move |id| {
            ED.with(|e| {
                let mut e = e.borrow_mut();
                settle(&mut e);
                let id = ClipId(id as u32);
                match e.selected {
                    None => e.selected = Some(id),
                    Some(s) if s == id => {}
                    Some(_) => match e.picked.iter().position(|&p| p == id) {
                        Some(k) => {
                            e.picked.remove(k);
                        }
                        None => e.picked.push(id),
                    },
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.editor().on_link_toggle({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let Some(sel) = e.selected else { return false };
                    if e.picked.is_empty() {
                        ops::unlink(&mut e.project, sel)
                    } else {
                        let ids: Vec<ClipId> = std::iter::once(sel).chain(e.picked.drain(..)).collect();
                        ops::link(&mut e.project, &ids)
                    }
                });
            }
        }
    });
    ui.editor().on_add_track({
        let weak = weak.clone();
        move |kind| {
            if let Some(ui) = weak.upgrade() {
                let kind = if kind == 0 { TrackKind::Video } else { TrackKind::Audio };
                edit(&ui, |e| ops::add_track(&mut e.project, kind).is_some());
            }
        }
    });
    ui.editor().on_remove_track({
        let weak = weak.clone();
        move |kind, lane| {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let track = e.project.tracks_of(track_kind(kind)).start + lane.max(0) as usize;
                    ops::remove_track(&mut e.project, track)
                });
            }
        }
    });
    ui.editor().on_move_track({
        let weak = weak.clone();
        move |kind, from, to| {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let start = e.project.tracks_of(track_kind(kind)).start;
                    ops::move_track(&mut e.project, start + from.max(0) as usize, start + to.max(0) as usize)
                });
            }
        }
    });
    ui.editor().on_drag({
        let weak = weak.clone();
        move |id, what, by, pps, to, done| {
            if let Some(ui) = weak.upgrade() {
                drag(&ui, ClipId(id as u32), what, by as f64, pps as f64, to, done);
            }
        }
    });
    ui.editor().on_split({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let made = ops::split(&mut e.project, e.playhead);
                    if let Some(&right) = made.first() {
                        e.selected = Some(right);
                    }
                    !made.is_empty()
                });
            }
        }
    });
    ui.editor().on_add_title({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let at = e.playhead;
                    let made = ops::add_title(&mut e.project, Title::new("Your text"), at, Time::from_secs(TITLE_SECS));
                    e.selected = made.or(e.selected);
                    made.is_some()
                });
            }
        }
    });
    ui.editor().on_crossfade({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, |e| {
                    let Some(id) = crossfade_target(&e.project, e.selected, e.playhead) else { return false };
                    e.selected = Some(id);
                    let have = e.project.clip(id).is_some_and(|c| c.crossfade > Time::ZERO);
                    !have && ops::set_crossfade(&mut e.project, id, Time::from_secs(CROSSFADE_SECS))
                });
            }
        }
    });
    ui.editor().on_delete(move |ripple| {
        if let Some(ui) = weak.upgrade() {
            edit(&ui, |e| {
                let Some(id) = e.selected else { return false };
                e.selected = None;
                if ripple {
                    ops::ripple_delete(&mut e.project, id)
                } else {
                    ops::delete(&mut e.project, id)
                }
            });
        }
    });
}

/// The window's track kinds: 0 video, else sound.
fn track_kind(k: i32) -> TrackKind {
    if k == 0 {
        TrackKind::Video
    } else {
        TrackKind::Audio
    }
}

/// The clip a crossfade goes into: the selected one if the clip before it
/// touches it, else the one at the video track's cut nearest the playhead.
fn crossfade_target(p: &Project, selected: Option<ClipId>, playhead: Time) -> Option<ClipId> {
    let joined = |t: usize, k: usize| k > 0 && p.tracks[t].clips[k - 1].end() == p.tracks[t].clips[k].at;
    if let Some((t, k)) = selected.and_then(|id| p.find(id)) {
        if joined(t, k) {
            return Some(p.tracks[t].clips[k].id);
        }
    }
    let clips = &p.tracks[0].clips;
    (1..clips.len()).filter(|&k| joined(0, k)).min_by_key(|&k| (clips[k].at - playhead).0.abs()).map(|k| clips[k].id)
}

/// A drag in progress (`done` on release), `by` seconds from where it started:
/// `what` 0 moves the clip (onto track `to` of its kind if that's another one,
/// the number of them for a new one; -1 its own), 1 and 2 trim its start and
/// end, 3 and 4 stretch them (Ctrl: its speed). Each step is worked out again
/// from the project as it was at the start, and the whole drag is one undo step.
/// While an edge is dragged the viewer shows the frame at it; on release, the playhead's again.
pub(super) fn drag(ui: &AppWindow, id: ClipId, what: i32, by: f64, pps: f64, to: i32, done: bool) {
    live_edit(ui, done, |e, before| {
        let mut p = before.clone();
        let Some(c) = before.clip(id).cloned() else { return p };
        let (by, tol) = (Time::from_secs(by), Time::from_secs(SNAP_PX / pps.max(0.001)));
        let pts = snap::points(before, Some(id), e.playhead);
        let snapped = |t: Time| snap::nearest(t, &pts, tol).unwrap_or(t);
        match what {
            0 => {
                let at = snap::clip_start(before, id, c.at + by, e.playhead, tol);
                let track = before.find(id).map_or(0, |f| f.0);
                let kind = before.tracks[track].kind;
                // A new track made while dragging grows the timeline under the
                // mouse: past the last one is still the one new track.
                let run = before.tracks_of(kind);
                let is_title = before.media(c.media).is_some_and(|m| m.title.is_some());
                let to = if is_title {
                    // A title between the titles track and the video tracks.
                    let video = before.tracks_of(TrackKind::Video);
                    match to {
                        -2 => Some(before.tracks_of(TrackKind::Text).start),
                        k => usize::try_from(k).ok().map(|k| video.start + k.min(video.len() - 1)),
                    }
                } else {
                    usize::try_from(to).ok().map(|k| run.start + k.min(run.len()))
                };
                match to {
                    Some(to) if to != track && (is_title || kind != TrackKind::Text) => {
                        ops::move_to_track(&mut p, id, to, at)
                    }
                    _ => ops::move_clip(&mut p, id, at),
                };
            }
            1 => {
                ops::trim(&mut p, id, Edge::Start, snapped(c.at + by));
            }
            2 => {
                ops::trim(&mut p, id, Edge::End, snapped(c.end() + by));
            }
            3 => {
                ops::stretch(&mut p, id, Edge::Start, snapped(c.at + by));
            }
            _ => {
                ops::stretch(&mut p, id, Edge::End, snapped(c.end() + by));
            }
        }
        p
    });
    if what == 0 {
        return;
    }
    if done {
        show_playhead(ui, true);
        return;
    }
    // Trimming: the picture at the edge being dragged (the clip's first frame
    // or its last), so you see where it will start or end.
    let edge = ED.with(|e| {
        let e = e.borrow();
        let c = e.project.clip(id)?;
        let t = if what == 1 || what == 3 { c.at } else { c.end() - e.project.rate.frame() };
        Some((e.project.clone(), t))
    });
    if let Some((p, t)) = edge {
        super::viewer().show(&super::as_viewed(ui, p), t, false);
    }
}
