// The Camera page's SRL_APP_TEST steps: `camera <what> [args]`, each as the page's button or drag would do it.

use super::{CameraOf, PAGE};
use crate::AppWindow;

pub(crate) fn step(ui: &AppWindow, arg: &str) {
    let mut words = arg.split_whitespace();
    let what = words.next().unwrap_or("");
    let n: Vec<f32> = words.map(|w| w.parse().unwrap_or(0.0)).collect();
    let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
    let s = ui.camera();
    match what {
        "open" => s.invoke_open_page(),
        "close" => s.invoke_close_page(),
        "shot" => s.invoke_add_shot(at(0) as i32),
        "slow" => s.invoke_add_slow(),
        "freeze" => s.invoke_add_freeze(),
        "moment" => s.invoke_moment(0),
        "seek" => s.invoke_seek(at(0)),
        "select" => s.invoke_select(at(0) as i32, at(1) as i32),
        "drag" => {
            s.invoke_drag(at(0) as i32, at(1) as i32, at(2) as i32, at(3), false);
            s.invoke_drag(at(0) as i32, at(1) as i32, at(2) as i32, at(3), true);
        }
        "value" => s.invoke_set_value(at(0) as i32, at(1), true),
        "kind" => s.invoke_set_kind(at(0) as i32),
        "follow" => s.invoke_set_follow(at(0) as i32),
        "delete" => s.invoke_delete(),
        "delete-key" => s.invoke_delete_key(),
        "clear" => s.invoke_clear_all(),
        "undo" => s.invoke_undo(),
        "reset-runner" => s.invoke_runner_reset(at(0) as i32),
        "start-here" => s.invoke_start_line_here(),
        "runners" => {
            use slint::Model;
            for (k, r) in s.get_runners().iter().enumerate() {
                eprintln!(
                    "test: runner {k}: {} | {:.3} – {:.3} | {} | followed {} | known {}",
                    r.name, r.from, r.to, r.label, r.followed, r.known
                );
            }
        }
        "render" => s.invoke_render(),
        "stop" => s.invoke_stop_render(),
        // Queue row n's camera path m (none: a new one); the live viewfinder: the game, a key (hold 0-2),
        // what it shows, a preview.
        "queue" => crate::queue::APP.with(|a| a.borrow().items.get(at(0) as usize).map(|it| it.id)).map_or_else(
            || eprintln!("test: no queue row {}", at(0)),
            |id| super::open_queue(ui, id, n.get(1).map(|m| *m as u32)),
        ),
        "game" => s.invoke_open_game(),
        "hold" => s.invoke_set_hold(at(0) as i32),
        "rehold" => s.invoke_change_hold(at(0) as i32),
        "key" => s.invoke_set_key(),
        "input" => super::live::input(ui, at(0) as u32, at(1) as i32, at(2) as i32),
        "view" => s.invoke_set_view(at(0) as i32),
        "preview" => s.invoke_preview(),
        "state" => eprintln!("test: camera {}", super::live::state()),
        "keys" => {
            let page = PAGE.with(|p| p.borrow().as_ref().map(|p| (p.item, p.no)));
            let keys = crate::queue::APP.with(|a| {
                let a = a.borrow();
                let it = a.items.iter().find(|it| Some(it.id) == page.map(|p| p.0))?;
                let p = it.paths.iter().find(|p| Some(p.no) == page.map(|p| p.1))?;
                Some((p.no, p.keys.clone(), p.part(it.clip_secs(), it.kind == crate::queue::Kind::SourceTv)))
            });
            match keys {
                Some((no, k, part)) => {
                    eprintln!(
                        "test: path #{no} part {part:?} camera {} speed {}",
                        k.camera.to_json(),
                        k.speed.to_json()
                    )
                }
                None => eprintln!("test: camera page not open"),
            }
        }
        _ => eprintln!("test: unknown camera step {what:?}"),
    }
}
