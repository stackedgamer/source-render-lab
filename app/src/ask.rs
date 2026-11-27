// A question over the window (the info card with answer buttons): what happens on each answer; Cancel or a click outside does nothing.

use crate::{AppWindow, Info};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;

type Then = Box<dyn Fn(&AppWindow, usize)>;

thread_local! {
    /// The open question's answers.
    static THEN: RefCell<Option<Then>> = RefCell::new(None);
}

/// Asks `title`; `answers` are its buttons (the first the suggested one), `then` gets the one picked.
pub(crate) fn ask(
    ui: &AppWindow,
    title: &str,
    body: &str,
    answers: &[&str],
    then: impl Fn(&AppWindow, usize) + 'static,
) {
    THEN.with(|t| *t.borrow_mut() = Some(Box::new(then)));
    let info = ui.global::<Info>();
    let answers: Vec<SharedString> = answers.iter().map(|a| (*a).into()).collect();
    info.set_title(title.into());
    info.set_body(body.into());
    info.set_answers(ModelRc::new(VecModel::from(answers)));
    info.set_open(true);
}

pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.global::<Info>().on_answered(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(then) = THEN.with(|t| t.borrow_mut().take()) {
            then(&ui, i as usize);
        }
    });
}
