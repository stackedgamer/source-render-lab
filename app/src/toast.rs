// Short messages at the bottom of the window, gone after a while.

use crate::{AppWindow, StateOf};
use slint::ComponentHandle;
use std::cell::Cell;

thread_local! {
    /// Counts messages shown, so an older one's timer leaves a newer one up.
    static SHOWN: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn toast(ui: &AppWindow, msg: &str) {
    toast_for(ui, msg, 2600);
}

/// A message at the bottom of the window for `ms` milliseconds.
pub(crate) fn toast_for(ui: &AppWindow, msg: &str, ms: u64) {
    let gen = SHOWN.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    ui.state().set_toast(msg.into());
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
        if SHOWN.with(|s| s.get()) == gen {
            if let Some(ui) = weak.upgrade() {
                ui.state().set_toast("".into());
            }
        }
    });
}
