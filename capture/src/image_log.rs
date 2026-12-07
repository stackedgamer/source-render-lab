// SRL_CAPTURE_LOG_IMAGES: a diagnostic that logs the images the game draws into and which ones its render passes use (and always logs multisampled ones while recording).

use crate::layer::device_for;
use crate::layer::key;
/// `SRL_CAPTURE_LOG_IMAGES=1`: log the images the game creates that it draws
/// into (render targets and depth buffers), with their sample count, and which
/// of them its render passes draw into. A diagnostic: it showed that the game
/// draws every frame into a multisampled picture when started with MSAA
/// (docs/game-folder.md). While recording, multisampled images are always
/// logged.
use ash::vk::{self, Handle};
use std::{
    collections::HashMap,
    mem::transmute,
    sync::{LazyLock, Mutex},
};
pub(crate) static LOG_IMAGES: LazyLock<bool> =
    LazyLock::new(|| std::env::var("SRL_CAPTURE_LOG_IMAGES").is_ok_and(|v| v == "1"));

pub(crate) unsafe extern "system" fn create_image(
    device: vk::Device,
    ci: *const vk::ImageCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::Image,
) -> vk::Result {
    let Some(dd) = device_for(key(device)) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    let c = &*ci;
    let attach = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT;
    // Without the diagnostic, only multisampled images are logged: the render
    // log then says whether the game draws with MSAA (docs/game-folder.md).
    if (*LOG_IMAGES && c.usage.intersects(attach)) || c.samples != vk::SampleCountFlags::TYPE_1 {
        log!("image {}x{} {:?} samples {:?} usage {:?}", c.extent.width, c.extent.height, c.format, c.samples, c.usage);
    }
    // Reading the game's depth (depth.rs) samples and copies depth images.
    let mut r = vk::Result::ERROR_FEATURE_NOT_PRESENT;
    if let Some(usage) = crate::depth::track::probe_usage(c) {
        let probed = vk::ImageCreateInfo { usage, ..*c };
        r = (dd.d.fp_v1_0().create_image)(device, &probed, alloc, out);
        if r == vk::Result::SUCCESS {
            crate::depth::track::created_image(&probed, *out);
        } else {
            log!("depth: {:?} {}x{} can't be sampled ({r:?})", c.format, c.extent.width, c.extent.height);
        }
    }
    if r != vk::Result::SUCCESS {
        r = (dd.d.fp_v1_0().create_image)(device, ci, alloc, out);
    }
    if r == vk::Result::SUCCESS && *LOG_IMAGES {
        IMAGE_INFO
            .lock()
            .unwrap()
            .images
            .insert((*out).as_raw(), (c.extent.width, c.extent.height, c.samples.as_raw()));
    }
    r
}

/// Diagnostic (`SRL_CAPTURE_LOG_IMAGES=1`): which images the game draws into.
/// Each render pass's colour attachment is counted by its size and sample
/// count, and the counts are logged per 200 presents.
#[derive(Default)]
pub(crate) struct ImageInfo {
    pub(crate) images: HashMap<u64, (u32, u32, u32)>,
    pub(crate) views: HashMap<u64, u64>,
    pub(crate) passes: HashMap<(u32, u32, u32), u64>,
    pub(crate) resolves: u64,
    pub(crate) presents: u64,
}

pub(crate) static IMAGE_INFO: LazyLock<Mutex<ImageInfo>> = LazyLock::new(Default::default);

pub(crate) unsafe extern "system" fn create_image_view(
    device: vk::Device,
    ci: *const vk::ImageViewCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::ImageView,
) -> vk::Result {
    let Some(dd) = device_for(key(device)) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    let r = (dd.d.fp_v1_0().create_image_view)(device, ci, alloc, out);
    if r == vk::Result::SUCCESS {
        if *LOG_IMAGES {
            IMAGE_INFO.lock().unwrap().views.insert((*out).as_raw(), (*ci).image.as_raw());
        }
        if *crate::depth::track::TRACKING {
            crate::depth::track::created_view(*out, (*ci).image);
        }
    }
    r
}

/// Before a pass begins. Returns a depth image to copy first (the 3D
/// skybox's, which the pass clears: track.rs `sky_due`).
pub(crate) unsafe fn count_rendering(
    cmd: vk::CommandBuffer,
    info: *const vk::RenderingInfo,
) -> Option<crate::depth::track::DepthImage> {
    let info = &*info;
    let sky = if *crate::depth::track::TRACKING { crate::depth::track::begin_rendering(cmd, info) } else { None };
    if crate::jitter::JITTER.is_some() {
        crate::jitter::begin_rendering(info, cmd);
    }
    if !*LOG_IMAGES {
        return sky;
    }
    let mut ii = IMAGE_INFO.lock().unwrap();
    for i in 0..info.color_attachment_count as usize {
        let a = &*info.p_color_attachments.add(i);
        let img = ii.views.get(&a.image_view.as_raw()).copied();
        let k = img.and_then(|img| ii.images.get(&img).copied()).unwrap_or((0, 0, 0));
        *ii.passes.entry(k).or_default() += 1;
        if a.resolve_image_view != vk::ImageView::null() {
            ii.resolves += 1;
        }
    }
    sky
}

pub(crate) unsafe extern "system" fn cmd_begin_rendering(cmd: vk::CommandBuffer, info: *const vk::RenderingInfo) {
    let sky = count_rendering(cmd, info);
    let Some(dd) = device_for(key(cmd)) else { return };
    if let Some(sky) = sky {
        crate::depth::sky_snapshot(&dd, cmd, &sky);
    }
    (dd.d.fp_v1_3().cmd_begin_rendering)(cmd, info);
}

pub(crate) unsafe extern "system" fn cmd_begin_rendering_khr(cmd: vk::CommandBuffer, info: *const vk::RenderingInfo) {
    let sky = count_rendering(cmd, info);
    let Some(dd) = device_for(key(cmd)) else { return };
    if let Some(sky) = sky {
        crate::depth::sky_snapshot(&dd, cmd, &sky);
    }
    let f: vk::PFN_vkCmdBeginRendering = transmute((dd.next_gdpa)(dd.handle, c"vkCmdBeginRenderingKHR".as_ptr()));
    f(cmd, info);
}

pub(crate) unsafe extern "system" fn cmd_resolve_image(
    cmd: vk::CommandBuffer,
    src: vk::Image,
    src_layout: vk::ImageLayout,
    dst: vk::Image,
    dst_layout: vk::ImageLayout,
    count: u32,
    regions: *const vk::ImageResolve,
) {
    IMAGE_INFO.lock().unwrap().resolves += 1;
    let Some(dd) = device_for(key(cmd)) else { return };
    (dd.d.fp_v1_0().cmd_resolve_image)(cmd, src, src_layout, dst, dst_layout, count, regions);
}

pub(crate) fn count_present() {
    if !*LOG_IMAGES {
        return;
    }
    let mut ii = IMAGE_INFO.lock().unwrap();
    ii.presents += 1;
    if ii.presents.is_multiple_of(200) {
        let mut v: Vec<_> = ii.passes.iter().map(|(k, n)| (*n, *k)).collect();
        v.sort_by(|a, b| b.cmp(a));
        let list: Vec<String> =
            v.iter().map(|(n, (w, h, s))| format!("{w}x{h}x{s}: {:.1}", *n as f64 / 200.0)).collect();
        log!(
            "render passes per frame, by colour target (w x h x samples): {}; resolves {:.1}",
            list.join(", "),
            ii.resolves as f64 / 200.0
        );
        ii.passes.clear();
        ii.resolves = 0;
    }
}
