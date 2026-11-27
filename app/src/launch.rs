// The launch screen: the window's first frames are only the logo (ui/launch.slint), quick to draw, so
// something shows at once; the screens are built after them (drawing them first takes about 0.4 s); a window too big for the screen is shrunk to fit.

use crate::{AppWindow, StateOf};
use slint::ComponentHandle;
use std::cell::Cell;
use std::time::Duration;

/// Launch frames drawn. The first is often drawn before the window is on
/// screen and lost, so a few go first, a little apart.
const FRAMES: u32 = 3;

thread_local! {
    static DRAWN: Cell<u32> = const { Cell::new(0) };
}

/// After a frame is drawn: another launch frame, or build the screens.
pub(crate) fn after_frame(ui: &AppWindow) {
    if ui.state().get_loaded() {
        return;
    }
    let n = DRAWN.with(|d| {
        d.set(d.get() + 1);
        d.get()
    });
    if n == 1 {
        fit_screen(ui);
    }
    // Not from inside the rendering callback: on the event loop.
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(40), move || {
        let Some(ui) = weak.upgrade() else { return };
        if n < FRAMES {
            ui.window().request_redraw();
        } else {
            ui.state().set_loaded(true);
        }
    });
}

/// Shrunk to fit when its usual size is bigger than the screen: 1440x900 at
/// 300 % display scaling is wider than a 3840x2160 screen (Windows test,
/// 2026-11-26), and moved onto it: Windows' default spot (432,432 there) left
/// the shrunk window past the right and bottom edges (the next test). Maximising
/// this early is ignored; a size is not.
fn fit_screen(ui: &AppWindow) {
    use slint::winit_030::WinitWindowAccessor;
    let fitted = ui.window().with_winit_window(|w| {
        let monitor = w.current_monitor()?;
        let (screen, origin) = (monitor.size(), monitor.position());
        let size = w.outer_size();
        let at = w.outer_position().ok()?;
        // 92 % of the screen leaves room for a taskbar and the title bar.
        let (sw, sh) = ((screen.width as f32 * 0.92) as i32, (screen.height as f32 * 0.92) as i32);
        let (ww, wh) = ((size.width as i32).min(sw), (size.height as i32).min(sh));
        let inside = at.x >= origin.x
            && at.y >= origin.y
            && at.x + ww <= origin.x + screen.width as i32
            && at.y + wh <= origin.y + sh;
        if ww == size.width as i32 && wh == size.height as i32 && inside {
            return None;
        }
        // The size set is the inside; the frame and title bar come on top.
        let inner = w.inner_size();
        let (fw, fh) = (size.width as i32 - inner.width as i32, size.height as i32 - inner.height as i32);
        let scale = w.scale_factor() as f32;
        let fit = slint::LogicalSize::new((ww - fw) as f32 / scale, (wh - fh) as f32 / scale);
        let place =
            slint::PhysicalPosition::new(origin.x + (screen.width as i32 - ww) / 2, origin.y + ((sh - wh) / 2).max(0));
        Some((fit, place))
    });
    if let Some(Some((fit, place))) = fitted {
        ui.window().set_size(fit);
        ui.window().set_position(place);
    }
}
