// The game's depth (docs/capture.md): finds the scene's depth buffer (track.rs), copies it before anything clears it (snapshot.rs), reads it at each present (read.rs) and works out the effects from it (look.rs: ambient occlusion, depth of field, haze, light shafts, bounced light, weather; gap.rs: the camera's motion for motion blur's gap fill; falling.rs: falling snow and rain's camera; open_sky.rs: where weather can fall); SRL_CAPTURE_DEPTH_DUMP saves it and the frame as pictures, SRL_CAPTURE_DEPTH_COST times the read on every present.

mod falling;
pub(crate) mod gap;
pub(crate) mod look;
pub(crate) mod open_sky;
mod params;
mod plain;
pub(crate) mod read;
mod snapshot;
pub(crate) mod track;

use crate::config::STARTED;
use crate::{DeviceData, DeviceState};
use ash::vk::{self, Handle};
pub(crate) use snapshot::snapshot;
pub(crate) use snapshot::{sky_depth, sky_snapshot, snapshot_depth};
use snapshot::{snapshot_destroy, snapshot_log};
use std::{collections::HashMap, ffi::CStr, sync::atomic::Ordering};
use track::DepthImage;

const RING: usize = 4;

/// `SRL_CAPTURE_DEPTH_DUMP=300,900`: the presents, counted from the start of
/// the recording, whose depth and frame are saved next to the video.
fn dump_at() -> Vec<u64> {
    std::env::var("SRL_CAPTURE_DEPTH_DUMP")
        .unwrap_or_default()
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect()
}

fn cost_on() -> bool {
    std::env::var("SRL_CAPTURE_DEPTH_COST").is_ok_and(|v| v == "1")
}

fn err(e: vk::Result) -> String {
    e.to_string()
}

pub(crate) struct Depth {
    pool: vk::CommandPool,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    /// Multisampled depth, single-sampled depth, the followed values, the effects per point, the plain frame kept, settled snow.
    pipes: [vk::Pipeline; 6],
    desc_pool: vk::DescriptorPool,
    sets: HashMap<(u64, u64, u64, i32, u64), vk::DescriptorSet>,
    views: HashMap<u64, vk::ImageView>,
    queries: vk::QueryPool,
    ring: Vec<(vk::CommandBuffer, vk::Fence, bool)>,
    /// Depth, then the frame packed as RGBA8: host-visible for dumps, on the GPU for timing.
    host: Option<(vk::Buffer, vk::DeviceMemory, *mut f32)>,
    gpu: Option<(vk::Buffer, vk::DeviceMemory)>,
    /// The effects at half resolution and the values followed between frames
    /// (depth.wgsl `look`), for the recording to apply; zeroed on first use.
    look: Option<(vk::Buffer, vk::DeviceMemory)>,
    look_zeroed: bool,
    look_frames: u64,
    /// The effects' reads since the recording started (weather building up over it).
    recorded_reads: u64,
    /// A plain frame was kept; its camera goes with the next read (read.rs).
    plain_camera_due: bool,
    /// This video frame's settled snow is kept for its other blended frames (settled.wgsl `kept_snow`).
    snow_kept: bool,
    /// The present being read is part of the recording or the viewfinder's (`on_present`).
    recorded: bool,
    /// The map's open-sky grid (open_sky.rs), with weather on.
    sky: Option<(vk::Buffer, vk::DeviceMemory)>,
    /// The present being read: its camera, and whether its view reads linear;
    /// the camera of the present before it (the gap fill's motion), and of the last seen.
    view: look::View,
    before: Option<look::View>,
    last: Option<look::View>,
    /// The present's place in the shutter's blended frames (None: unknown),
    /// and falling snow and rain's clock (falling.rs).
    phase: Option<u64>,
    fall: falling::FallClock,
    srgb: bool,
    dump: Vec<u64>,
    /// The dump's depth file name: "depth", or "skydepth" for the 3D skybox's.
    dump_name: &'static str,
    cost: bool,
    presents: u64,
    chosen: u64,
    reads: u64,
    gpu_ns: f64,
    gpu_max_ns: f64,
    /// Per log period: draws and passes per depth image, and presents with no depth drawn.
    period: HashMap<u64, (DepthImage, u64, u64, u64)>,
    empty: u64,
}

unsafe impl Send for Depth {}

unsafe fn buffer(dd: &DeviceData, size: u64, host: bool) -> Result<(vk::Buffer, vk::DeviceMemory), String> {
    let d = &dd.d;
    let buf = d
        .create_buffer(
            &vk::BufferCreateInfo::default().size(size).usage(
                vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_DST
                    | vk::BufferUsageFlags::TRANSFER_SRC,
            ),
            None,
        )
        .map_err(err)?;
    let req = d.get_buffer_memory_requirements(buf);
    let want = if host {
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT
    } else {
        vk::MemoryPropertyFlags::DEVICE_LOCAL
    };
    let props = &dd.mem_props;
    let index = (0..props.memory_type_count)
        .find(|&i| req.memory_type_bits & (1 << i) != 0 && props.memory_types[i as usize].property_flags.contains(want))
        .ok_or("no memory for the depth")?;
    let mem = d
        .allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index), None)
        .map_err(err)?;
    d.bind_buffer_memory(buf, mem, 0).map_err(err)?;
    Ok((buf, mem))
}

/// A buffer holding `words`, written once from the CPU: on the card where it can
/// be written directly (most cards have such memory), else in shared memory.
unsafe fn filled_buffer(dd: &DeviceData, words: &[u32]) -> Result<(vk::Buffer, vk::DeviceMemory), String> {
    let d = &dd.d;
    let size = (4 * words.len()).max(4) as u64;
    let buf = d
        .create_buffer(&vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::STORAGE_BUFFER), None)
        .map_err(err)?;
    let req = d.get_buffer_memory_requirements(buf);
    let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
    let props = &dd.mem_props;
    let fits = |want: vk::MemoryPropertyFlags| {
        (0..props.memory_type_count).find(|&i| {
            let t = props.memory_types[i as usize];
            req.memory_type_bits & (1 << i) != 0
                && t.property_flags.contains(want)
                && props.memory_heaps[t.heap_index as usize].size >= 4 * req.size
        })
    };
    let index = fits(host | vk::MemoryPropertyFlags::DEVICE_LOCAL)
        .or_else(|| fits(host))
        .ok_or("no memory for the open sky")?;
    let mem = d
        .allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index), None)
        .map_err(err)?;
    d.bind_buffer_memory(buf, mem, 0).map_err(err)?;
    let at = d.map_memory(mem, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(err)? as *mut u32;
    std::ptr::copy_nonoverlapping(words.as_ptr(), at, words.len());
    d.unmap_memory(mem);
    Ok((buf, mem))
}

impl Depth {
    unsafe fn create(dd: &DeviceData, family: u32, window: vk::Extent2D) -> Result<Self, String> {
        let d = &dd.d;
        let binding = |i, ty| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        };
        let bindings = [
            binding(0, vk::DescriptorType::SAMPLED_IMAGE),
            binding(1, vk::DescriptorType::SAMPLED_IMAGE),
            binding(2, vk::DescriptorType::STORAGE_BUFFER),
            binding(3, vk::DescriptorType::SAMPLED_IMAGE),
            binding(4, vk::DescriptorType::STORAGE_BUFFER),
            binding(5, vk::DescriptorType::STORAGE_BUFFER),
            binding(6, vk::DescriptorType::SAMPLED_IMAGE),
            binding(7, vk::DescriptorType::SAMPLED_IMAGE),
        ];
        let set_layout = d
            .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None)
            .map_err(err)?;
        let push =
            [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::COMPUTE).size(params::PARAMS_SIZE)];
        let layout = d
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(std::slice::from_ref(&set_layout))
                    .push_constant_ranges(&push),
                None,
            )
            .map_err(err)?;
        let pipeline = |spv: &[u8], entry: &CStr| -> Result<vk::Pipeline, String> {
            let spv = ash::util::read_spv(&mut std::io::Cursor::new(spv)).map_err(|e| e.to_string())?;
            let module =
                d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spv), None).map_err(err)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(entry);
            let made = d.create_compute_pipelines(
                vk::PipelineCache::null(),
                &[vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout)],
                None,
            );
            d.destroy_shader_module(module, None);
            Ok(made.map_err(|(_, e)| e.to_string())?[0])
        };
        let pipes = [
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/depth_ms.spv")), c"depth_ms")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/depth_one.spv")), c"depth_one")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/follow.spv")), c"follow")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/look_at.spv")), c"look_at")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/plain_keep.spv")), c"plain_keep")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/snow_pixels.spv")), c"snow_pixels")?,
        ];
        let sizes = [
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: 288 },
            vk::DescriptorPoolSize { ty: vk::DescriptorType::STORAGE_BUFFER, descriptor_count: 192 },
        ];
        let desc_pool = d
            .create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(64).pool_sizes(&sizes), None)
            .map_err(err)?;
        let pool = d
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(err)?;
        let mut ring = Vec::new();
        for cmd in crate::gpu_resources::command_buffers(dd, pool, RING)? {
            ring.push((cmd, d.create_fence(&vk::FenceCreateInfo::default(), None).map_err(err)?, false));
        }
        let queries = d
            .create_query_pool(
                &vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(2 * RING as u32),
                None,
            )
            .map_err(err)?;
        let (dump, cost) = (dump_at(), cost_on());
        let look = if look::LOOK.any() {
            for line in look::describe() {
                log!("{line}");
            }
            let points = window.width.div_ceil(2) as u64 * window.height.div_ceil(2) as u64;
            // Bounced light adds the camera and each point's surface, the gap
            // fill the camera's motion and each point's (depth.wgsl `look`).
            Some(buffer(dd, look::LOOK.buffer_len(points) * 16, false)?)
        } else {
            None
        };
        let sky = match open_sky::OPEN_SKY.as_ref().filter(|_| look::LOOK.weather.is_some()) {
            Some(s) => Some(filled_buffer(dd, &s.words)?),
            None => None,
        };
        log!("depth: dumps at presents {dump:?}, timing every read: {cost}");
        Ok(Depth {
            pool,
            set_layout,
            layout,
            pipes,
            desc_pool,
            sets: HashMap::new(),
            views: HashMap::new(),
            queries,
            ring,
            host: None,
            gpu: None,
            look,
            look_zeroed: false,
            look_frames: 0,
            recorded_reads: 0,
            plain_camera_due: false,
            snow_kept: false,
            recorded: true,
            phase: None,
            fall: Default::default(),
            sky,
            view: look::View::default(),
            before: None,
            last: None,
            srgb: false,
            dump,
            dump_name: "depth",
            cost,
            presents: 0,
            chosen: 0,
            reads: 0,
            gpu_ns: 0.0,
            gpu_max_ns: 0.0,
            period: HashMap::new(),
            empty: 0,
        })
    }

    /// Logs, per 1000 presents, the depth images drawn into and the read times.
    fn note(&mut self, counts: &[(DepthImage, u64, u64)]) {
        if counts.is_empty() {
            self.empty += 1;
        }
        for (img, draws, passes) in counts {
            let e = self.period.entry(img.image.as_raw()).or_insert((*img, 0, 0, 0));
            e.0 = *img;
            e.1 += draws;
            e.2 += passes;
            e.3 += (counts[0].0.image == img.image) as u64;
        }
        if !self.presents.is_multiple_of(1000) {
            return;
        }
        let mut v: Vec<_> = self.period.drain().map(|(_, v)| v).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1));
        let list: Vec<String> = v
            .iter()
            .map(|(i, draws, passes, top)| {
                format!(
                    "{:#x} {}x{} {:?} x{} {:?}: {:.1} draws {:.1} passes, most draws in {top}",
                    i.image.as_raw(),
                    i.extent.width,
                    i.extent.height,
                    i.format,
                    i.samples.as_raw(),
                    i.layout,
                    *draws as f64 / 1000.0,
                    *passes as f64 / 1000.0
                )
            })
            .collect();
        log!("depth per present (last 1000, {} with no depth drawn): {}", self.empty, list.join("; "));
        self.empty = 0;
        snapshot_log();
        if self.reads > 0 {
            log!(
                "depth reads: {}, GPU {:.3} ms each on average, {:.3} ms at most",
                self.reads,
                self.gpu_ns / self.reads as f64 / 1e6,
                self.gpu_max_ns / 1e6
            );
        }
    }

    pub(crate) unsafe fn destroy(self, d: &ash::Device) {
        snapshot_destroy(d);
        for v in self.views.values() {
            d.destroy_image_view(*v, None);
        }
        for (_, f, _) in &self.ring {
            d.destroy_fence(*f, None);
        }
        for (b, m) in self.gpu.into_iter().chain(self.look).chain(self.sky).chain(self.host.map(|(b, m, _)| (b, m))) {
            d.destroy_buffer(b, None);
            d.free_memory(m, None);
        }
        d.destroy_query_pool(self.queries, None);
        d.destroy_command_pool(self.pool, None);
        d.destroy_descriptor_pool(self.desc_pool, None);
        for p in self.pipes {
            d.destroy_pipeline(p, None);
        }
        d.destroy_pipeline_layout(self.layout, None);
        d.destroy_descriptor_set_layout(self.set_layout, None);
    }
}

/// Called at every present before the recording's own work: picks the scene's
/// depth image and reads it if asked. Returns whether ambient occlusion was
/// worked out for this frame, for the recording to apply; only for frames the
/// video `uses`. A `plain` frame (srl_tickrate's, never blended in) is kept
/// for the overcast and the snow's light (overcast.wgsl). `phase`: its place
/// in the shutter (falling rain's camera). `recorded`: the frame is part of
/// the recording (or the viewfinder's); before it, in the run up to the
/// clip, nothing is worked out that only the video's frames need (settled
/// snow, falling snow and rain), only what follows over time.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn on_present(
    dd: &DeviceData,
    st: &mut DeviceState,
    queue: vk::Queue,
    pi: &vk::PresentInfoKHR,
    uses: bool,
    plain: bool,
    view: look::View,
    phase: Option<u64>,
    recorded: bool,
) -> Result<bool, String> {
    if pi.swapchain_count == 0 {
        return Ok(false);
    }
    let Some(sc) = st.swapchains.get(&(*pi.p_swapchains).as_raw()) else { return Ok(false) };
    let window = sc.extent;
    let (counts, seq) = track::frame_counts(window);
    // Made before the recording starts, so its first frame has the occlusion.
    if st.depth.is_none() {
        let family = *st.queue_family.get(&queue.as_raw()).ok_or("present queue was never seen")?;
        st.depth = Some(Depth::create(dd, family, window)?);
    }
    let started = STARTED.load(Ordering::Relaxed);
    let probe = st.depth.as_mut().unwrap();
    // Every present, used or not: the one before a blended frame is one game
    // step earlier, frame skipping's long frame too (drawn at its end).
    probe.before = probe.last.replace(view);
    if started {
        probe.presents += 1;
        probe.note(&counts);
    }
    // A present the game's drawing hasn't been seen for yet (it records ahead
    // and behind) still has the last copy of the scene's depth.
    let Some((img, draws, _)) = counts.iter().find(|(d, ..)| d.extent == window).copied().or_else(|| {
        let s = snapshot_depth()?;
        Some((s, 0, 0))
    }) else {
        return Ok(false);
    };
    if draws > 0 && probe.chosen != img.image.as_raw() {
        log!(
            "depth: present {} picks {:#x} {}x{} {:?} x{} ({draws} draws)",
            probe.presents,
            img.image.as_raw(),
            img.extent.width,
            img.extent.height,
            img.format,
            img.samples.as_raw()
        );
        probe.chosen = img.image.as_raw();
    }
    let dump = started && probe.dump.contains(&probe.presents);
    if started && (dump || probe.presents.is_multiple_of(500)) {
        log!("depth passes before present {}: {seq}", probe.presents);
    }
    let effects = probe.look.is_some() && uses;
    let plain = plain && probe.look.is_some() && look::LOOK.plain_room();
    if !dump && !effects && !plain && !(probe.cost && started) {
        return Ok(false);
    }
    let index = *pi.p_image_indices as usize;
    if sc.views.is_empty() {
        return Err("the swapchain can't be read".into());
    }
    let frame = (sc.images[index], sc.views[index]);
    let srgb = matches!(sc.format, vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB);
    let img = snapshot_depth().unwrap_or(img);
    let probe = st.depth.as_mut().unwrap();
    probe.view = view;
    probe.phase = phase;
    probe.recorded = recorded;
    probe.srgb = srgb;
    if effects || probe.cost {
        probe.read(dd, queue, &img, frame, read::Read::Effects)?;
        probe.recorded_reads += started as u64;
    }
    if plain {
        probe.read(dd, queue, &img, frame, read::Read::Plain)?;
    }
    if dump {
        probe.read(dd, queue, &img, frame, read::Read::Dump)?;
        if let Some(sky) = sky_depth() {
            probe.dump_name = "skydepth";
            let r = probe.read(dd, queue, &sky, frame, read::Read::Dump);
            probe.dump_name = "depth";
            r?;
        }
    }
    Ok(effects)
}

impl Depth {
    /// The buffer the effects are written to, if any is on.
    pub(crate) fn look_buffer(&self) -> Option<vk::Buffer> {
        self.look.map(|(b, _)| b)
    }

    /// The open-sky grid, with weather on.
    pub(crate) fn sky_buffer(&self) -> Option<vk::Buffer> {
        self.sky.map(|(b, _)| b)
    }
}
