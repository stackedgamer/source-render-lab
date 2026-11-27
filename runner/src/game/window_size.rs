// Whether the game recorded at the size asked: it won't open a window bigger than the screen.

use crate::error::{Kind, RenderError, Result};

/// An error once the layer's log says it records at another size than
/// `(w, h)`: the game drew smaller, at the screen's size, where the clock
/// can't report a bigger screen (`clock/srl_clock_screen.h`; Windows).
pub fn check(log: &str, (w, h): (u32, u32)) -> Result<()> {
    let Some(got) = log.lines().find_map(|l| l.split("[srl-capture] recording ").nth(1)) else { return Ok(()) };
    let got = got.split_whitespace().next().unwrap_or("");
    if w == 0 || got == format!("{w}x{h}") {
        return Ok(());
    }
    Err(RenderError::new(
        Kind::Game,
        format!(
            "the game drew at {}, not the {w} × {h} asked (bigger than this screen); pick a smaller video size",
            got.replace('x', " × ")
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn only_another_size_fails() {
        let log = "x\n[srl-capture] recording 1920x1080 at 60 fps as NV12, 3 frames\n";
        assert!(check(log, (1920, 1080)).is_ok());
        assert!(check("not yet\n", (2560, 1440)).is_ok());
        let e = check(log, (2560, 1440)).unwrap_err();
        assert!(e.to_string().contains("1920 × 1080, not the 2560 × 1440"), "{e}");
    }
}
