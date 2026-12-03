// Where something dragged on a picture lands (a clip in the editor's viewer, an
// overlay on the preview): Shift keeps it to one line, and its edges and
// middle catch on the picture's edges and middle unless Ctrl is held.

/// The picture's edges and middle, as shares of its width or height.
const LINES: [f64; 3] = [0.0, 0.5, 1.0];

/// One drag step: the clip's box when the press came (x0, y0, x1, y1, shares
/// of the picture), how far the mouse has moved, and how near (shares) a
/// line catches it.
pub(crate) struct Step {
    pub b: [f64; 4],
    pub dx: f64,
    pub dy: f64,
    pub straight: bool,
    pub snap: bool,
    pub reach: (f64, f64),
}

/// Where it lands: the move, and the lines it caught on (for guides), across then down.
#[derive(Debug, PartialEq)]
pub(crate) struct Landing {
    pub dx: f64,
    pub dy: f64,
    pub guide_x: Option<f64>,
    pub guide_y: Option<f64>,
}

pub(crate) fn land(s: &Step) -> Landing {
    let (mut dx, mut dy) = (s.dx, s.dy);
    // Straight: along whichever way it has gone further, so it can still turn mid-drag.
    let (free_x, free_y) = if s.straight { (dx.abs() >= dy.abs(), dy.abs() > dx.abs()) } else { (true, true) };
    if !free_x {
        dx = 0.0;
    }
    if !free_y {
        dy = 0.0;
    }
    let mut guide_x = None;
    let mut guide_y = None;
    if s.snap && free_x {
        if let Some((by, line)) = catch(s.b[0] + dx, s.b[2] + dx, s.reach.0) {
            dx += by;
            guide_x = Some(line);
        }
    }
    if s.snap && free_y {
        if let Some((by, line)) = catch(s.b[1] + dy, s.b[3] + dy, s.reach.1) {
            dy += by;
            guide_y = Some(line);
        }
    }
    Landing { dx, dy, guide_x, guide_y }
}

/// The nearest line one of the box's edges or its middle is within reach of:
/// how far to move to sit on it, and the line.
fn catch(lo: f64, hi: f64, reach: f64) -> Option<(f64, f64)> {
    let mid = (lo + hi) / 2.0;
    [lo, mid, hi]
        .into_iter()
        .flat_map(|at| LINES.map(|line| (line - at, line)))
        .filter(|(by, _)| by.abs() <= reach)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

#[cfg(test)]
mod test {
    use super::*;

    fn step(dx: f64, dy: f64, straight: bool, snap: bool) -> Step {
        Step { b: [0.1, 0.1, 0.3, 0.2], dx, dy, straight, snap, reach: (0.01, 0.01) }
    }

    #[test]
    fn straight_keeps_the_longer_way() {
        let l = land(&step(0.2, 0.05, true, false));
        assert_eq!((l.dx, l.dy), (0.2, 0.0));
        let l = land(&step(0.02, -0.1, true, false));
        assert_eq!((l.dx, l.dy), (0.0, -0.1));
    }

    #[test]
    fn middle_catches_on_the_middle() {
        // The box's middle is at 0.2; moved 0.295 it would sit at 0.495.
        let l = land(&step(0.295, 0.0, false, true));
        assert!((l.dx - 0.3).abs() < 1e-9);
        assert_eq!(l.guide_x, Some(0.5));
        assert_eq!(l.guide_y, None);
    }

    #[test]
    fn edges_catch_on_edges_and_ctrl_lets_go() {
        let l = land(&step(-0.095, 0.795, false, true));
        assert!((l.dx + 0.1).abs() < 1e-9 && (l.dy - 0.8).abs() < 1e-9);
        assert_eq!((l.guide_x, l.guide_y), (Some(0.0), Some(1.0)));
        let l = land(&step(-0.095, 0.795, false, false));
        assert_eq!((l.dx, l.dy, l.guide_x), (-0.095, 0.795, None));
    }

    #[test]
    fn the_held_line_never_catches() {
        // Straight across: down stays put even though the top is near the middle line.
        let mut s = step(0.2, 0.005, true, true);
        s.b[1] = 0.497;
        let l = land(&s);
        assert_eq!((l.dy, l.guide_y), (0.0, None));
    }
}
