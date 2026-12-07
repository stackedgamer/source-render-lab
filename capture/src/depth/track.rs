// The game's depth: which depth image the game's draws go into and when it is cleared, so the scene's depth can be picked the way ReShade does (most draws) and copied before a clear.

use crate::config::CONFIG;
use ash::vk::{self, Handle};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

/// On when ambient occlusion or a depth debug switch is set and the layer
/// records at all (so never without -insecure).
pub(crate) static TRACKING: LazyLock<bool> = LazyLock::new(|| {
    CONFIG.active()
        && (super::look::LOOK.any()
            || ["SRL_CAPTURE_DEPTH_DUMP", "SRL_CAPTURE_DEPTH_COST", "SRL_CAPTURE_TRAILS"]
                .iter()
                .any(|k| std::env::var(k).is_ok_and(|v| !v.is_empty())))
});

/// The map has a 3D skybox (`SRL_CAPTURE_SKYBOX`, the runner's, from its
/// sky_camera): its depth is copied before the game clears it (`sky_due`).
pub(crate) static SKYBOX: LazyLock<bool> =
    LazyLock::new(|| std::env::var("SRL_CAPTURE_SKYBOX").is_ok_and(|v| !v.is_empty()));

/// The frame just presented had its 3D skybox's depth copied: the copy is
/// this frame's, not one left from a frame before (indoors the game skips
/// the skybox).
static SKY_FRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn sky_fresh() -> bool {
    SKY_FRESH.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DepthImage {
    pub image: vk::Image,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
    pub samples: vk::SampleCountFlags,
    /// The layout the last render pass that used it drew in: the layout it is
    /// most likely in when the frame is presented.
    pub layout: vk::ImageLayout,
}

struct Pass {
    image: u64,
    load: vk::AttachmentLoadOp,
    draws: u64,
    /// The most draws the depth held at a point it could be copied (a clear
    /// inside the pass, or its end).
    peak: u64,
    clears: u32,
    copies: u32,
}

/// What a pass began with, to resume it after stopping it for a copy.
struct Begun {
    image: u64,
    pass: usize,
    flags: vk::RenderingFlags,
    area: vk::Rect2D,
    layers: u32,
    view_mask: u32,
    colour: Vec<vk::RenderingAttachmentInfo<'static>>,
    depth: vk::RenderingAttachmentInfo<'static>,
    stencil: Option<vk::RenderingAttachmentInfo<'static>>,
}

#[derive(Default)]
struct Tracker {
    images: HashMap<u64, DepthImage>,
    views: HashMap<u64, u64>,
    /// The pass each command buffer is drawing in, on a depth image.
    current: HashMap<u64, Begun>,
    /// The depth passes since the last present, in recording order.
    seq: Vec<Pass>,
    /// Passes before the first one in `seq`.
    seq_base: usize,
    /// Draws in each depth image since it was last cleared, in recording order.
    content: HashMap<u64, u64>,
    /// The scene's depth image and the draws that make it worth copying: a
    /// third of the most it held at a copy point last frame. It is copied
    /// before anything clears it and at the end of each pass, so the last copy
    /// before the present holds the whole scene (demos clear it before then).
    /// Not 3/4: the 3D skybox is drawn into it first and can hold more draws
    /// than a scene of a few walls, which then went uncopied and the
    /// occlusion showed the skybox's shapes on the walls.
    snap: Option<(u64, u64)>,
    /// Draws per depth image since the last present.
    draws: HashMap<u64, u64>,
    /// Render passes per depth image since the last present.
    passes: HashMap<u64, u64>,
    /// The points the scene's depth was worth copying at in this game frame
    /// (counted from the pass that begins by clearing it), and the index of
    /// the last one in the frame before: only that one and any later are
    /// copied, as the last copy is the one read (one copy per frame, not 2-3).
    points: u32,
    last_point: u32,
    /// This frame's 3D skybox depth was copied (`sky_due`).
    sky_taken: bool,
}

static TRACK: LazyLock<Mutex<Tracker>> = LazyLock::new(Default::default);

pub(crate) fn is_depth(f: vk::Format) -> bool {
    matches!(
        f,
        vk::Format::D16_UNORM
            | vk::Format::X8_D24_UNORM_PACK32
            | vk::Format::D32_SFLOAT
            | vk::Format::D16_UNORM_S8_UINT
            | vk::Format::D24_UNORM_S8_UINT
            | vk::Format::D32_SFLOAT_S8_UINT
    )
}

pub(crate) fn has_stencil(f: vk::Format) -> bool {
    matches!(f, vk::Format::D16_UNORM_S8_UINT | vk::Format::D24_UNORM_S8_UINT | vk::Format::D32_SFLOAT_S8_UINT)
}

/// The usage a depth image is created with while probing: the probe samples
/// it, or copies it.
pub(crate) fn probe_usage(ci: &vk::ImageCreateInfo) -> Option<vk::ImageUsageFlags> {
    (*TRACKING && is_depth(ci.format) && ci.usage.contains(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT))
        .then_some(ci.usage | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC)
}

pub(crate) fn created_image(ci: &vk::ImageCreateInfo, image: vk::Image) {
    if !is_depth(ci.format) || !ci.usage.contains(vk::ImageUsageFlags::SAMPLED) {
        return;
    }
    let extent = vk::Extent2D { width: ci.extent.width, height: ci.extent.height };
    let info = DepthImage { image, format: ci.format, extent, samples: ci.samples, layout: vk::ImageLayout::UNDEFINED };
    TRACK.lock().unwrap().images.insert(image.as_raw(), info);
}

pub(crate) fn created_view(view: vk::ImageView, image: vk::Image) {
    let mut t = TRACK.lock().unwrap();
    if t.images.contains_key(&image.as_raw()) {
        t.views.insert(view.as_raw(), image.as_raw());
    }
}

/// A pass begins. Returns the scene's depth if it holds the 3D skybox and
/// this pass clears it: to copy before the pass begins.
pub(crate) unsafe fn begin_rendering(cmd: vk::CommandBuffer, info: &vk::RenderingInfo) -> Option<DepthImage> {
    let mut t = TRACK.lock().unwrap();
    let a = info.p_depth_attachment.as_ref().filter(|a| a.image_view != vk::ImageView::null());
    let Some((a, img)) = a.and_then(|a| Some((a, t.views.get(&a.image_view.as_raw()).copied()?))) else {
        t.current.remove(&cmd.as_raw());
        return None;
    };
    let n = t.seq_base + t.seq.len();
    t.seq.push(Pass { image: img, load: a.load_op, draws: 0, peak: 0, clears: 0, copies: 0 });
    let mut sky = None;
    if a.load_op != vk::AttachmentLoadOp::LOAD {
        if sky_due(&mut t, img) {
            sky = t.images.get(&img).copied();
        }
        t.content.insert(img, 0);
        if t.snap.is_some_and(|(s, _)| s == img) && t.points > 0 {
            t.last_point = t.points - 1;
            t.points = 0;
        }
    }
    *t.passes.entry(img).or_default() += 1;
    if let Some(d) = t.images.get_mut(&img) {
        d.layout = a.image_layout;
    }
    let colour = if info.color_attachment_count == 0 {
        Vec::new()
    } else {
        std::slice::from_raw_parts(info.p_color_attachments, info.color_attachment_count as usize).to_vec()
    };
    let begun = Begun {
        image: img,
        pass: n,
        flags: info.flags,
        area: info.render_area,
        layers: info.layer_count,
        view_mask: info.view_mask,
        colour: std::mem::transmute::<Vec<vk::RenderingAttachmentInfo<'_>>, Vec<vk::RenderingAttachmentInfo<'static>>>(
            colour,
        ),
        depth: std::mem::transmute::<vk::RenderingAttachmentInfo<'_>, vk::RenderingAttachmentInfo<'static>>(*a),
        stencil: info.p_stencil_attachment.as_ref().map(|s| std::mem::transmute(*s)),
    };
    t.current.insert(cmd.as_raw(), begun);
    sky
}

/// Whether the scene's depth, about to be cleared, holds the 3D skybox: the
/// first clear in a frame of what that frame drew into it (Source draws the
/// skybox first, then clears the depth for the world). Counts it.
fn sky_due(t: &mut Tracker, img: u64) -> bool {
    if !*SKYBOX || t.sky_taken || t.snap.is_none_or(|(s, _)| s != img) {
        return false;
    }
    let held = t.content.get(&img).copied().unwrap_or(0);
    let drawn = t.draws.get(&img).copied().unwrap_or(0);
    t.sky_taken = held > 0 && drawn > 0;
    t.sky_taken
}

/// Whether the scene's depth, as it is now, should be copied; counts the copy.
/// `possible`: false where the layer can't copy it (a pass that doesn't keep
/// what it drew), which then doesn't count as a point to copy at.
fn worth_copying(t: &mut Tracker, img: u64, pass: usize, possible: bool) -> bool {
    let held = t.content.get(&img).copied().unwrap_or(0);
    let base = t.seq_base;
    let Some(p) = pass.checked_sub(base).and_then(|i| t.seq.get_mut(i)) else { return false };
    p.peak = p.peak.max(held);
    let Some((snap_img, min)) = t.snap else { return false };
    if img != snap_img || held < min || !possible {
        return false;
    }
    // If a game frame ever has fewer points than the one before, it gets no
    // fresh copy and the occlusion uses the frame before's, a millisecond of
    // game time older.
    let point = t.points;
    t.points += 1;
    if point < t.last_point {
        return false;
    }
    t.seq[pass - base].copies += 1;
    true
}

/// At the end of a pass: the depth image to copy now, if it holds the scene.
pub(crate) fn end_rendering(cmd: vk::CommandBuffer) -> Option<DepthImage> {
    let mut t = TRACK.lock().unwrap();
    let b = t.current.remove(&cmd.as_raw())?;
    worth_copying(&mut t, b.image, b.pass, true).then(|| t.images.get(&b.image).copied()).flatten()
}

/// A clear inside a pass. If it clears the scene's depth, the pass is stopped,
/// the depth copied and the pass resumed (loading what it drew) before the
/// clear goes ahead.
pub(crate) unsafe fn clear_attachments(dd: &crate::DeviceData, cmd: vk::CommandBuffer, atts: &[vk::ClearAttachment]) {
    if !atts.iter().any(|a| a.aspect_mask.contains(vk::ImageAspectFlags::DEPTH)) {
        return;
    }
    let mut t = TRACK.lock().unwrap();
    let Some(b) = t.current.get(&cmd.as_raw()) else { return };
    let (img, pass) = (b.image, b.pass);
    // Stopping the pass to copy must keep what it drew.
    let stored = |a: &vk::RenderingAttachmentInfo| {
        a.image_view == vk::ImageView::null() || a.store_op == vk::AttachmentStoreOp::STORE
    };
    let possible = b.colour.iter().chain([&b.depth]).chain(b.stencil.iter()).all(stored);
    let copy = worth_copying(&mut t, img, pass, possible);
    let sky = sky_due(&mut t, img) && possible;
    let base = t.seq_base;
    if let Some(p) = pass.checked_sub(base).and_then(|i| t.seq.get_mut(i)) {
        p.clears += 1;
    }
    t.content.insert(img, 0);
    if !copy && !sky {
        return;
    }
    let b = &t.current[&cmd.as_raw()];
    let Some(depth) = t.images.get(&img).copied() else { return };
    let load = |a: &vk::RenderingAttachmentInfo<'static>| vk::RenderingAttachmentInfo {
        load_op: vk::AttachmentLoadOp::LOAD,
        ..*a
    };
    let colour: Vec<_> = b.colour.iter().map(load).collect();
    let (d, s) = (load(&b.depth), b.stencil.as_ref().map(load));
    let mut info = vk::RenderingInfo::default()
        .flags(b.flags)
        .render_area(b.area)
        .layer_count(b.layers)
        .view_mask(b.view_mask)
        .color_attachments(&colour)
        .depth_attachment(&d);
    if let Some(s) = &s {
        info = info.stencil_attachment(s);
    }
    drop(t);
    (dd.d.fp_v1_3().cmd_end_rendering)(cmd);
    if sky {
        super::snapshot::sky_snapshot(dd, cmd, &depth);
    }
    if copy {
        super::snapshot(dd, cmd, &depth);
    }
    (dd.d.fp_v1_3().cmd_begin_rendering)(cmd, &info);
}

/// Before every draw: counted for the depth, and the shifted viewports put in
/// force (`jitter.rs`).
unsafe fn before_draw(cmd: vk::CommandBuffer) {
    if *TRACKING {
        draw(cmd);
    }
    crate::jitter::draw(cmd);
}

pub(crate) fn draw(cmd: vk::CommandBuffer) {
    let mut t = TRACK.lock().unwrap();
    let t = &mut *t;
    if let Some(b) = t.current.get(&cmd.as_raw()) {
        *t.draws.entry(b.image).or_default() += 1;
        *t.content.entry(b.image).or_default() += 1;
        if let Some(p) = b.pass.checked_sub(t.seq_base).and_then(|i| t.seq.get_mut(i)) {
            p.draws += 1;
        }
    }
}

/// Per present: the depth images drawn into since the last one, most draws
/// first, with their draws and render passes; the passes in order, for the
/// log. The scene's is the first one the size of the window.
pub(crate) fn frame_counts(window: vk::Extent2D) -> (Vec<(DepthImage, u64, u64)>, String) {
    let mut t = TRACK.lock().unwrap();
    let t = &mut *t;
    t.seq_base += t.seq.len();
    SKY_FRESH.store(t.sky_taken, std::sync::atomic::Ordering::Relaxed);
    t.sky_taken = false;
    let mut v: Vec<_> = t
        .draws
        .drain()
        .filter_map(|(img, n)| Some((*t.images.get(&img)?, n, t.passes.get(&img).copied().unwrap_or(0))))
        .collect();
    t.passes.clear();
    v.sort_by_key(|a| std::cmp::Reverse(a.1));
    if let Some((top, ..)) = v.iter().find(|(d, ..)| d.extent == window) {
        let big = t.seq.iter().filter(|p| p.image == top.image.as_raw()).map(|p| p.peak).max().unwrap_or(0);
        t.snap = Some((top.image.as_raw(), (big / 3).max(1)));
    }
    let seq: Vec<String> = t
        .seq
        .drain(..)
        .map(|p| {
            let clears = if p.clears > 0 { format!(" {} clears", p.clears) } else { String::new() };
            let copies = if p.copies > 0 { format!(" COPIED x{}", p.copies) } else { String::new() };
            format!("{:#x} {:?} {} draws, held {}{clears}{copies}", p.image, p.load, p.draws, p.peak)
        })
        .collect();
    (v, seq.join(", "))
}

pub(crate) unsafe extern "system" fn cmd_end_rendering(cmd: vk::CommandBuffer) {
    let Some(dd) = crate::layer::device_for(crate::layer::key(cmd)) else { return };
    (dd.d.fp_v1_3().cmd_end_rendering)(cmd);
    ended(&dd, cmd);
}

pub(crate) unsafe extern "system" fn cmd_end_rendering_khr(cmd: vk::CommandBuffer) {
    let Some(dd) = crate::layer::device_for(crate::layer::key(cmd)) else { return };
    let f: vk::PFN_vkCmdEndRendering = std::mem::transmute((dd.next_gdpa)(dd.handle, c"vkCmdEndRenderingKHR".as_ptr()));
    f(cmd);
    ended(&dd, cmd);
}

/// After a pass: the copy of the scene's depth, if due; the end of a scene
/// pass for the shifted viewports.
unsafe fn ended(dd: &crate::DeviceData, cmd: vk::CommandBuffer) {
    if crate::jitter::JITTER.is_some() {
        crate::jitter::end_rendering(cmd);
    }
    if !*TRACKING {
        return;
    }
    if let Some(img) = end_rendering(cmd) {
        super::snapshot(dd, cmd, &img);
    }
}

pub(crate) unsafe extern "system" fn cmd_clear_attachments(
    cmd: vk::CommandBuffer,
    count: u32,
    atts: *const vk::ClearAttachment,
    rect_count: u32,
    rects: *const vk::ClearRect,
) {
    let Some(dd) = crate::layer::device_for(crate::layer::key(cmd)) else { return };
    clear_attachments(&dd, cmd, std::slice::from_raw_parts(atts, count as usize));
    (dd.d.fp_v1_0().cmd_clear_attachments)(cmd, count, atts, rect_count, rects);
}

pub(crate) unsafe extern "system" fn cmd_draw(cmd: vk::CommandBuffer, vc: u32, ic: u32, fv: u32, fi: u32) {
    before_draw(cmd);
    let Some(dd) = crate::layer::device_for(crate::layer::key(cmd)) else { return };
    (dd.d.fp_v1_0().cmd_draw)(cmd, vc, ic, fv, fi);
}

pub(crate) unsafe extern "system" fn cmd_draw_indexed(
    cmd: vk::CommandBuffer,
    ic: u32,
    inst: u32,
    fi: u32,
    vo: i32,
    finst: u32,
) {
    before_draw(cmd);
    let Some(dd) = crate::layer::device_for(crate::layer::key(cmd)) else { return };
    (dd.d.fp_v1_0().cmd_draw_indexed)(cmd, ic, inst, fi, vo, finst);
}
