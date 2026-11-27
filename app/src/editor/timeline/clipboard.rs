// Copy, cut and paste on the timeline (Ctrl+C / X / V and the right-click
// menu): the editor's clipboard edits, kept in `Ed::clipboard` across projects.

use super::super::{edit, EditorOf, ED};
use crate::AppWindow;
use slint::ComponentHandle;
use srl_editor::edit as ops;
use srl_editor::project::ClipId;
use srl_editor::time::Time;

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_copy({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                copy(&ui);
            }
        }
    });
    ui.editor().on_cut({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                if copy(&ui) {
                    ui.editor().invoke_delete(false);
                }
            }
        }
    });
    ui.editor().on_paste({
        let weak = weak.clone();
        move |at| {
            let Some(ui) = weak.upgrade() else { return };
            let mut end = None;
            edit(&ui, |e| {
                // The playhead stops on the last frame: there, paste after it, so
                // pasting again and again lines the copies up.
                let last = e.project.duration();
                let at = match at {
                    _ if at >= 0.0 => Time::from_secs(at as f64),
                    _ if e.playhead + e.project.rate.frame() >= last => last,
                    _ => e.playhead,
                };
                let made = ops::paste(&mut e.project, &e.clipboard, at);
                end = made.iter().filter_map(|&id| e.project.clip(id)).map(|c| c.end()).max();
                e.selected = made.first().copied().or(e.selected);
                e.picked.clear();
                !made.is_empty()
            });
            // The playhead to the pasted clips' end: pasting again puts the next copy after them.
            if let Some(end) = end {
                super::super::playback::seek(&ui, |_, _| end, true);
            }
        }
    });
}

/// Copies the selected clip and the picked ones (with what they are linked to); false if none.
fn copy(ui: &AppWindow) -> bool {
    let copied = ED.with(|e| {
        let mut e = e.borrow_mut();
        let ids: Vec<ClipId> = e.selected.into_iter().chain(e.picked.iter().copied()).collect();
        let board = ops::copy(&e.project, &ids);
        let any = !board.is_empty();
        if any {
            e.clipboard = board;
        }
        any
    });
    ui.editor().set_can_paste(ED.with(|e| !e.borrow().clipboard.is_empty()));
    copied
}
