// What the timeline shows: the clips as the window's rows (in a fixed order,
// so a dragged clip keeps its row), the tracks, and the undo and link buttons.

use crate::editor::{EditorOf, ED};
use crate::{AppWindow, TlClip};
use slint::{Model, ModelRc, VecModel};
use srl_editor::edit as ops;
use srl_editor::project::{Clip, ClipId, Project, TrackKind};
use std::rc::Rc;

thread_local! {
    pub(super) static CLIPS: Rc<VecModel<TlClip>> = Rc::new(VecModel::default());
}

/// The clips into the window's rows (ordered by id, updated in place).
pub(in crate::editor) fn show(ui: &AppWindow) {
    let (rows, duration, frame, selected, undo, redo) = ED.with(|e| {
        let e = e.borrow();
        let p = &e.project;
        let with_sel: Vec<ClipId> =
            e.selected.map(|id| p.group(id)).unwrap_or_default().into_iter().chain(e.picked.iter().copied()).collect();
        let mut rows: Vec<TlClip> = p
            .tracks
            .iter()
            .enumerate()
            .flat_map(|(k, tr)| tr.clips.iter().map(move |c| (k, tr.kind, c)))
            .map(|(k, kind, c)| {
                let m = p.media(c.media);
                TlClip {
                    id: c.id.0 as i32,
                    name: format!("{}{}", speed_tag(c), m.map(|m| m.name()).unwrap_or_default()).into(),
                    start: c.at.secs() as f32,
                    len: c.len.secs() as f32,
                    selected: e.selected == Some(c.id),
                    hue: p.media.iter().position(|m| m.id == c.media).unwrap_or(0) as i32 % 6,
                    track: match kind {
                        TrackKind::Video => 0,
                        TrackKind::Audio => 1,
                        TrackKind::Text => 2,
                    },
                    lane: (k - p.tracks_of(kind).start) as i32,
                    linked: c.link.is_some(),
                    text: m.is_some_and(|m| m.title.is_some()),
                    with_sel: e.selected != Some(c.id) && with_sel.contains(&c.id),
                    keys: keys_of(p, c),
                    fade_in: c.fade_in.secs() as f32,
                    fade_out: c.fade_out.secs() as f32,
                    xfade: c.crossfade.secs() as f32,
                    xfade_lead: p.halves(c.crossfade).0.secs() as f32,
                }
            })
            .collect();
        rows.sort_by_key(|r| r.id);
        let sel = e.selected.map(|c| c.0 as i32).unwrap_or(-1);
        (rows, p.duration().secs(), p.rate.frame().secs(), sel, e.history.can_undo(), e.history.can_redo())
    });
    ED.with(|e| {
        let e = e.borrow();
        let p = &e.project;
        let s = ui.editor();
        let empty = |kind| {
            let v: Vec<bool> = p.tracks_of(kind).map(|t| p.tracks[t].clips.is_empty()).collect();
            ModelRc::new(VecModel::from(v))
        };
        s.set_video_tracks(p.video_tracks() as i32);
        s.set_sound_tracks(p.tracks_of(TrackKind::Audio).len() as i32);
        s.set_video_empty(empty(TrackKind::Video));
        s.set_sound_empty(empty(TrackKind::Audio));
        let linked = e.selected.and_then(|id| p.clip(id)).is_some_and(|c| c.link.is_some());
        s.set_link_label(if e.picked.is_empty() { "Unlink" } else { "Link" }.into());
        s.set_link_enabled(if e.picked.is_empty() { linked } else { true });
        super::range::show(ui, p);
    });
    ui.editor().set_has_titles(rows.iter().any(|r| r.track == 2));
    CLIPS.with(|m| {
        let same = m.row_count() == rows.len() && m.iter().zip(&rows).all(|(a, b)| a.id == b.id);
        if same {
            for (k, r) in rows.into_iter().enumerate() {
                if m.row_data(k).as_ref() != Some(&r) {
                    m.set_row_data(k, r);
                }
            }
        } else {
            m.set_vec(rows);
        }
    });
    let s = ui.editor();
    s.set_duration(duration as f32);
    s.set_frame_len(frame as f32);
    s.set_selected(selected);
    s.set_can_undo(undo);
    s.set_can_redo(redo);
}

/// A clip's keys inside it, seconds from its start.
fn keys_of(p: &Project, c: &Clip) -> ModelRc<f32> {
    let inside = ops::key_times(p, c).into_iter().map(|k| (k - c.at).secs() as f32);
    ModelRc::new(VecModel::from(inside.collect::<Vec<_>>()))
}

/// Its speed before its name, when it isn't 100 %: "50 % · ", or "Speed ramp · ".
fn speed_tag(c: &Clip) -> String {
    if c.plain() {
        String::new()
    } else if c.speed.keys.is_empty() {
        format!("{} % · ", (c.speed.value * 10.0).round() / 10.0)
    } else {
        "Speed ramp · ".to_string()
    }
}

/// Zooms out to the whole timeline if its end is out of view (after adding a clip).
pub(in crate::editor) fn reveal_end(ui: &AppWindow) {
    let s = ui.editor();
    let visible_end = s.get_view_start() + s.get_track_px() / s.get_pps();
    if s.get_duration() > visible_end || s.get_view_start() > 0.0 {
        s.invoke_fit();
    }
}
