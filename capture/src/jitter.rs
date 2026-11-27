// Edges smoothed by the motion blur: each game frame's scene is drawn shifted by its own fraction of a pixel (a Halton pattern), so the blended frames average every edge over the pixel, like supersampling.

use crate::config::CONFIG;
use ash::vk::{self, Handle};
use std::{
    collections::HashMap,
    mem::transmute,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// On with `SRL_CAPTURE_JITTER=<pixels>` (the spread, up to 1: a whole pixel)
/// when the layer records and the video blends at least two frames.
pub(crate) static JITTER: LazyLock<Option<f32>> = LazyLock::new(|| {
    let spread = std::env::var("SRL_CAPTURE_JITTER").ok()?.parse::<f32>().ok().filter(|s| *s > 0.0)?;
    let on = CONFIG.out.is_some() && CONFIG.blur_frames > 1;
    if on {
        log!("edges from the blur: {} frames shifted within {} px", CONFIG.blur_frames, spread.min(1.0));
    }
    on.then_some(spread.min(1.0))
});

/// The window's size (width << 32 | height), from the swapchain: a pass of
/// this size with a depth buffer draws the scene.
static WINDOW: AtomicU64 = AtomicU64::new(0);

pub(crate) fn set_window(e: vk::Extent2D) {
    WINDOW.store((e.width as u64) << 32 | e.height as u64, Ordering::Relaxed);
}

#[derive(Default)]
struct Cmd {
    /// The viewports the game last set in this command buffer, and whether
    /// through `vkCmdSetViewportWithCount`.
    set: Vec<vk::Viewport>,
    with_count: bool,
    /// In a pass drawing the scene.
    scene: bool,
    /// The shift the viewports in force carry, if any.
    applied: Option<(f32, f32)>,
}

#[derive(Default)]
struct State {
    cmds: HashMap<u64, Cmd>,
    /// Game frames seen, in recording order: counted at the first clear of the
    /// scene's depth (a window-sized pass beginning with it) after the scene
    /// was drawn. A frame begins with one such clear, sometimes in a pass of
    /// its own before the drawing; the presents' copies to the window have no
    /// depth, and other clears come before the frame draws anything.
    frame: u64,
    drawn: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

/// Where each of the K blended frames of a video frame is shifted: K points
/// of a rank-1 lattice, one per column and one per row of the pixel, spread
/// as evenly as such a lattice can be. Frame `n` takes point `(n x order) mod
/// K`, so any K frames in a row take every point once (the average shift is
/// zero whatever frame a video frame starts on) and the shift doesn't follow
/// the frame's place in the shutter.
#[derive(Clone, Copy)]
struct Pattern {
    k: u64,
    rows: u64,
    order: u64,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Pattern {
    fn new(k: u64) -> Self {
        let k = k.max(1);
        let coprime: Vec<u64> = (1..k.max(2)).filter(|&z| gcd(z, k) == 1).collect();
        let point = |z: u64, i: u64| (i as f64 / k as f64, ((i * z) % k) as f64 / k as f64);
        let wrap = |v: f64| v.min(1.0 - v);
        // The lattice's shortest step between two points, then how many cells
        // of a coarse grid it fills.
        let grid = (k as f64).sqrt().floor().max(1.0);
        let score = |z: u64| {
            let near = (1..k).map(|i| point(z, i)).map(|(x, y)| wrap(x).hypot(wrap(y))).fold(f64::MAX, f64::min);
            let mut cells: Vec<(u64, u64)> =
                (0..k).map(|i| point(z, i)).map(|(x, y)| ((x * grid) as u64, (y * grid) as u64)).collect();
            cells.sort_unstable();
            cells.dedup();
            ((near * k as f64 * 1000.0).round() as u64, cells.len())
        };
        let rows = coprime.iter().copied().max_by_key(|&z| (score(z), std::cmp::Reverse(z))).unwrap_or(1);
        let golden = k as f64 * 0.618_034;
        let order = coprime
            .iter()
            .copied()
            .min_by(|a, b| (*a as f64 - golden).abs().total_cmp(&(*b as f64 - golden).abs()))
            .unwrap_or(1);
        Pattern { k, rows, order }
    }

    /// The shift of game frame `frame` in pixels, each way within ±spread/2.
    fn shift(&self, frame: u64, spread: f32) -> (f32, f32) {
        let i = (frame % self.k) * self.order % self.k;
        let at = |n: u64| ((n as f32 + 0.5) / self.k as f32 - 0.5) * spread;
        (at(i), at(i * self.rows % self.k))
    }
}

static PATTERN: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(CONFIG.blur_frames));

fn shift(frame: u64, spread: f32) -> (f32, f32) {
    PATTERN.shift(frame, spread)
}

/// A viewport shifted by `d` pixels and grown by one pixel around its centre
/// (a 0.05% zoom), so the shifted picture still covers the window's edges.
fn shifted(v: &vk::Viewport, d: (f32, f32)) -> vk::Viewport {
    let grow = 1.0 + 1.0 / v.width.abs().min(v.height.abs()).max(1.0);
    let (w, h) = (v.width * grow, v.height * grow);
    vk::Viewport { x: v.x - (w - v.width) / 2.0 + d.0, y: v.y - (h - v.height) / 2.0 + d.1, width: w, height: h, ..*v }
}

pub(crate) unsafe fn begin_rendering(info: &vk::RenderingInfo, cmd: vk::CommandBuffer) {
    let window = WINDOW.load(Ordering::Relaxed);
    let area = info.render_area.extent;
    let depth = info.p_depth_attachment.as_ref().filter(|a| a.image_view != vk::ImageView::null());
    let scene = depth.is_some() && ((area.width as u64) << 32 | area.height as u64) == window;
    let mut s = STATE.lock().unwrap();
    if scene && s.drawn && depth.is_some_and(|a| a.load_op == vk::AttachmentLoadOp::CLEAR) {
        s.frame += 1;
        s.drawn = false;
    }
    s.cmds.entry(cmd.as_raw()).or_default().scene = scene;
}

pub(crate) fn end_rendering(cmd: vk::CommandBuffer) {
    if let Some(c) = STATE.lock().unwrap().cmds.get_mut(&cmd.as_raw()) {
        c.scene = false;
    }
}

/// Before a draw: puts the shifted viewports in force in a scene pass, the
/// game's own elsewhere.
pub(crate) unsafe fn draw(cmd: vk::CommandBuffer) {
    let Some(spread) = *JITTER else { return };
    let mut s = STATE.lock().unwrap();
    let frame = s.frame;
    let Some(c) = s.cmds.get_mut(&cmd.as_raw()) else { return };
    let scene = c.scene;
    let want = scene.then(|| shift(frame, spread));
    s.drawn |= scene;
    let Some(c) = s.cmds.get_mut(&cmd.as_raw()) else { return };
    if want == c.applied || c.set.is_empty() {
        return;
    }
    c.applied = want;
    let v: Vec<_> = c.set.iter().map(|v| want.map_or(*v, |d| shifted(v, d))).collect();
    let with_count = c.with_count;
    drop(s);
    emit(cmd, &v, with_count);
}

unsafe fn emit(cmd: vk::CommandBuffer, v: &[vk::Viewport], with_count: bool) {
    let Some(dd) = crate::layer::device_for(crate::layer::key(cmd)) else { return };
    if with_count {
        let f: vk::PFN_vkCmdSetViewportWithCount =
            transmute((dd.next_gdpa)(dd.handle, c"vkCmdSetViewportWithCount".as_ptr()));
        f(cmd, v.len() as u32, v.as_ptr());
    } else {
        (dd.d.fp_v1_0().cmd_set_viewport)(cmd, 0, v.len() as u32, v.as_ptr());
    }
}

/// The game's viewports: kept, and passed on shifted while in a scene pass.
unsafe fn set(cmd: vk::CommandBuffer, first: u32, v: &[vk::Viewport], with_count: bool) {
    let spread = JITTER.unwrap_or(0.0);
    let mut s = STATE.lock().unwrap();
    let frame = s.frame;
    let c = s.cmds.entry(cmd.as_raw()).or_default();
    let first = first as usize;
    if with_count {
        c.set.clear();
    }
    if c.set.len() < first + v.len() {
        c.set.resize(first + v.len(), vk::Viewport::default());
    }
    c.set[first..first + v.len()].copy_from_slice(v);
    c.with_count = with_count;
    c.applied = c.scene.then(|| shift(frame, spread));
    let out: Vec<_> = c.set.iter().map(|x| c.applied.map_or(*x, |d| shifted(x, d))).collect();
    drop(s);
    emit(cmd, &out, with_count);
}

pub(crate) unsafe extern "system" fn cmd_set_viewport(
    cmd: vk::CommandBuffer,
    first: u32,
    count: u32,
    v: *const vk::Viewport,
) {
    set(cmd, first, std::slice::from_raw_parts(v, count as usize), false);
}

pub(crate) unsafe extern "system" fn cmd_set_viewport_with_count(
    cmd: vk::CommandBuffer,
    count: u32,
    v: *const vk::Viewport,
) {
    set(cmd, 0, std::slice::from_raw_parts(v, count as usize), true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_in_a_row_fill_the_pixel() {
        for k in [2, 3, 8, 16, 17, 32, 64] {
            let p = Pattern::new(k);
            for start in [0, 5, 1001] {
                let pts: Vec<_> = (start..start + k).map(|f| p.shift(f, 1.0)).collect();
                // One per column and one per row; no net shift.
                let mut cols: Vec<_> = pts.iter().map(|q| ((q.0 + 0.5) * k as f32) as u64).collect();
                let mut rows: Vec<_> = pts.iter().map(|q| ((q.1 + 0.5) * k as f32) as u64).collect();
                cols.sort_unstable();
                rows.sort_unstable();
                assert_eq!(cols, (0..k).collect::<Vec<_>>());
                assert_eq!(rows, (0..k).collect::<Vec<_>>());
                let mean = pts.iter().fold((0.0, 0.0), |a, q| (a.0 + q.0, a.1 + q.1));
                assert!(mean.0.abs() < 1e-4 && mean.1.abs() < 1e-4);
            }
        }
        // The reference 64 x 0.25: 16 frames fill every quarter of the pixel.
        let p = Pattern::new(16);
        let mut cells: Vec<_> = (0..16)
            .map(|f| p.shift(f, 1.0))
            .map(|(x, y)| (((x + 0.5) * 4.0) as u32, ((y + 0.5) * 4.0) as u32))
            .collect();
        cells.sort_unstable();
        cells.dedup();
        assert_eq!(cells.len(), 16);
    }

    #[test]
    fn a_shifted_viewport_still_covers_the_window() {
        let v = vk::Viewport { x: 0.0, y: 1080.0, width: 1920.0, height: -1080.0, min_depth: 0.0, max_depth: 1.0 };
        for d in [(-0.5, -0.5), (0.5, 0.5)] {
            let s = shifted(&v, d);
            assert!(s.x <= 0.0 && s.x + s.width >= 1920.0);
            let (lo, hi) = (s.y.min(s.y + s.height), s.y.max(s.y + s.height));
            assert!(lo <= 0.0 && hi >= 1080.0);
        }
    }
}
