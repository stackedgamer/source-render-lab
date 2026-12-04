// Keys for SRL_APP_TEST, sent to the window as the system would: key <text>
// (a press: s, t, Delete, Left, Up, Escape, Return, ...; Ctrl+s, Shift+Alt+Left
// with those held), hold / let-go <Shift|Ctrl|Alt> (held across steps, as
// during a drag made of press / move / release, test_script.rs).

use crate::AppWindow;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

fn modifier(name: &str) -> Option<SharedString> {
    Some(match name {
        "Ctrl" => Key::Control.into(),
        "Shift" => Key::Shift.into(),
        "Alt" => Key::Alt.into(),
        _ => return None,
    })
}

pub(super) fn step(ui: &AppWindow, cmd: &str, arg: &str) {
    let w = ui.window();
    match cmd {
        "key" => {
            let mut parts: Vec<&str> = arg.split('+').collect();
            let key = parts.pop().unwrap_or_default();
            let held: Vec<SharedString> = parts.into_iter().filter_map(modifier).collect();
            for m in &held {
                w.dispatch_event(WindowEvent::KeyPressed { text: m.clone() });
            }
            let text: SharedString = match key {
                "Escape" => Key::Escape.into(),
                "Return" => Key::Return.into(),
                "Delete" => Key::Delete.into(),
                "Left" => Key::LeftArrow.into(),
                "Right" => Key::RightArrow.into(),
                "Up" => Key::UpArrow.into(),
                "Down" => Key::DownArrow.into(),
                "Home" => Key::Home.into(),
                "End" => Key::End.into(),
                "Space" => " ".into(),
                t => t.into(),
            };
            w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            w.dispatch_event(WindowEvent::KeyReleased { text });
            for m in held.into_iter().rev() {
                w.dispatch_event(WindowEvent::KeyReleased { text: m });
            }
        }
        "hold" | "let-go" => {
            if let Some(text) = modifier(arg) {
                w.dispatch_event(if cmd == "hold" {
                    WindowEvent::KeyPressed { text }
                } else {
                    WindowEvent::KeyReleased { text }
                });
            }
        }
        _ => {}
    }
}
