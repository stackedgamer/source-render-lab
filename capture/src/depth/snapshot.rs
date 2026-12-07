// The game's depth: copying the scene's depth inside the game's own command buffer, before a later pass clears it; and the 3D skybox's, before the game clears it for the world.

use super::err;
use super::track::{self, DepthImage};
use crate::DeviceData;
use ash::vk;

/// A copy of the scene's depth, taken in the game's own command buffer right
/// after the pass that drew the scene, so a later pass that clears the depth
/// (demos) doesn't matter. Read at the present instead of the live image.
struct Snapshot {
    depth: DepthImage,
    mem: vk::DeviceMemory,
    queries: vk::QueryPool,
    copies: u64,
    copied_ns: f64,
    timed: u64,
}

unsafe impl Send for Snapshot {}

type Slot = std::sync::Mutex<Option<Snapshot>>;
static SNAPSHOT: Slot = std::sync::Mutex::new(None);
/// The 3D skybox's depth: Source draws the skybox into the scene's depth
/// first, then clears it for the world (track.rs `sky_due`).
static SKY: Slot = std::sync::Mutex::new(None);
const SNAP_QUERIES: u64 = 16;

impl Snapshot {
    unsafe fn create(dd: &DeviceData, src: &DepthImage) -> Result<Self, String> {
        let d = &dd.d;
        let image = d
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(src.format)
                    .extent(vk::Extent3D { width: src.extent.width, height: src.extent.height, depth: 1 })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(src.samples)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED),
                None,
            )
            .map_err(err)?;
        let req = d.get_image_memory_requirements(image);
        let props = &dd.mem_props;
        let index = (0..props.memory_type_count)
            .find(|&i| {
                req.memory_type_bits & (1 << i) != 0
                    && props.memory_types[i as usize].property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            })
            .ok_or("no device-local memory")?;
        let mem = d
            .allocate_memory(
                &vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index),
                None,
            )
            .map_err(err)?;
        d.bind_image_memory(image, mem, 0).map_err(err)?;
        let queries = d
            .create_query_pool(
                &vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2 * SNAP_QUERIES as u32),
                None,
            )
            .map_err(err)?;
        log!("depth: copying depth ({:?} x{})", src.format, src.samples.as_raw());
        let depth = DepthImage { image, layout: vk::ImageLayout::UNDEFINED, ..*src };
        Ok(Snapshot { depth, mem, queries, copies: 0, copied_ns: 0.0, timed: 0 })
    }
}

/// Records the copy of `src` into the snapshot, in the game's command buffer
/// `cmd` just after the scene's pass ended.
pub(crate) unsafe fn snapshot(dd: &DeviceData, cmd: vk::CommandBuffer, src: &DepthImage) {
    copy_into(&SNAPSHOT, dd, cmd, src);
}

/// Records the copy of `src`, holding the 3D skybox, before the game clears it.
pub(crate) unsafe fn sky_snapshot(dd: &DeviceData, cmd: vk::CommandBuffer, src: &DepthImage) {
    copy_into(&SKY, dd, cmd, src);
}

unsafe fn copy_into(slot: &Slot, dd: &DeviceData, cmd: vk::CommandBuffer, src: &DepthImage) {
    let mut guard = slot.lock().unwrap();
    if guard.as_ref().is_some_and(|s| s.depth.extent != src.extent || s.depth.format != src.format) {
        // The old copy may still be in use on the GPU: left alone (a debug test).
        log!("depth: the scene's depth changed size, copying into a new image");
        *guard = None;
    }
    if guard.is_none() {
        match Snapshot::create(dd, src) {
            Ok(s) => *guard = Some(s),
            Err(e) => {
                log!("depth: no copy: {e}");
                return;
            }
        }
    }
    let snap = guard.as_mut().unwrap();
    let d = &dd.d;
    // The copy recorded SNAP_QUERIES / 2 copies ago has long finished.
    let q = (snap.copies % SNAP_QUERIES) as u32;
    if snap.copies >= SNAP_QUERIES {
        let mut ts = [0u64; 2];
        if d.get_query_pool_results(snap.queries, 2 * q, &mut ts, vk::QueryResultFlags::TYPE_64).is_ok() {
            snap.copied_ns += ts[1].wrapping_sub(ts[0]) as f64 * dd.timestamp_period as f64;
            snap.timed += 1;
        }
    }
    snap.copies += 1;
    let range = |aspect| vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1);
    let all_aspects = if track::has_stencil(src.format) {
        vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
    } else {
        vk::ImageAspectFlags::DEPTH
    };
    let barrier = |image, old, new, src_access, dst_access| {
        vk::ImageMemoryBarrier::default()
            .old_layout(old)
            .new_layout(new)
            .src_access_mask(src_access)
            .dst_access_mask(dst_access)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range(all_aspects))
    };
    let ds_rw = vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE;
    let ro = vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL;
    let (all, transfer) = (vk::PipelineStageFlags::ALL_COMMANDS, vk::PipelineStageFlags::TRANSFER);
    let tests = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    let none = vk::DependencyFlags::empty();
    d.cmd_reset_query_pool(cmd, snap.queries, 2 * q, 2);
    d.cmd_pipeline_barrier(
        cmd,
        all,
        transfer,
        none,
        &[],
        &[],
        &[
            barrier(
                src.image,
                src.layout,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                ds_rw,
                vk::AccessFlags::TRANSFER_READ,
            ),
            barrier(
                snap.depth.image,
                snap.depth.layout,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::TRANSFER_WRITE,
            ),
        ],
    );
    d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, snap.queries, 2 * q);
    let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::DEPTH).layer_count(1);
    let region = vk::ImageCopy::default().src_subresource(layers).dst_subresource(layers).extent(vk::Extent3D {
        width: src.extent.width,
        height: src.extent.height,
        depth: 1,
    });
    d.cmd_copy_image(
        cmd,
        src.image,
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        snap.depth.image,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        &[region],
    );
    d.cmd_pipeline_barrier(
        cmd,
        transfer,
        tests | vk::PipelineStageFlags::COMPUTE_SHADER,
        none,
        &[],
        &[],
        &[
            barrier(src.image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, src.layout, vk::AccessFlags::empty(), ds_rw),
            barrier(
                snap.depth.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                ro,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::SHADER_READ,
            ),
        ],
    );
    d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, snap.queries, 2 * q + 1);
    snap.depth.layout = ro;
}

/// The snapshot to read at the present, if the scene's depth has been copied.
pub(crate) fn snapshot_depth() -> Option<DepthImage> {
    SNAPSHOT.lock().unwrap().as_ref().map(|s| s.depth)
}

/// The 3D skybox's depth, if it has been copied.
pub(crate) fn sky_depth() -> Option<DepthImage> {
    SKY.lock().unwrap().as_ref().map(|s| s.depth)
}

pub(super) fn snapshot_log() {
    if let Some(s) = SNAPSHOT.lock().unwrap().as_ref()
        && s.timed > 0
    {
        log!("depth copies: {}, GPU {:.3} ms each on average", s.copies, s.copied_ns / s.timed as f64 / 1e6);
    }
}

pub(super) unsafe fn snapshot_destroy(d: &ash::Device) {
    for slot in [&SNAPSHOT, &SKY] {
        if let Some(s) = slot.lock().unwrap().take() {
            d.destroy_image(s.depth.image, None);
            d.free_memory(s.mem, None);
            d.destroy_query_pool(s.queries, None);
        }
    }
}
