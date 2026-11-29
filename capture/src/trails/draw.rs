// Path trails and name tags on the GPU: the paths and tags in a buffer, a picture the size of the window they are drawn into each blended game frame (trail.wgsl, tag.wgsl), for the blend to add over the frame.

use super::{Paths, camera, parse};
use crate::DeviceData;
use crate::depth::look::View;
use crate::depth::track::DepthImage;
use ash::vk::{self, Handle};
use std::ffi::CStr;

const FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const PUSH: u32 = 128;

fn err(e: vk::Result) -> String {
    e.to_string()
}

pub(crate) struct Trails {
    paths: Paths,
    /// Where each runner's points, jumps and tag start in the buffer (in vec4s).
    bases: Vec<(u32, u32, u32)>,
    image: vk::Image,
    memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    buffer: (vk::Buffer, vk::DeviceMemory),
    pass: vk::RenderPass,
    framebuffer: vk::Framebuffer,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    /// Trails then name tags, each with fragment stages reading multisampled depth, and single.
    pipes: [vk::Pipeline; 4],
    desc_pool: vk::DescriptorPool,
    /// The descriptor set and the depth view it reads.
    set: Option<(u64, vk::ImageView, vk::DescriptorSet)>,
    extent: vk::Extent2D,
    pub drawn: u64,
    /// The viewfinder: the clock's number of the file loaded (live.rs).
    pub(super) loaded: u32,
}

unsafe impl Send for Trails {}

unsafe fn memory(
    dd: &DeviceData,
    req: vk::MemoryRequirements,
    want: vk::MemoryPropertyFlags,
) -> Result<vk::DeviceMemory, String> {
    let props = &dd.mem_props;
    let index = (0..props.memory_type_count)
        .find(|&i| req.memory_type_bits & (1 << i) != 0 && props.memory_types[i as usize].property_flags.contains(want))
        .ok_or("no memory for the trails")?;
    dd.d.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index), None)
        .map_err(err)
}

impl Trails {
    /// From `SRL_CAPTURE_TRAILS` (the runner's file); None without it. A file
    /// that can't be read is logged and leaves the trails out. The viewfinder
    /// starts with none and loads the file when the clock says (live.rs).
    pub(crate) unsafe fn start(dd: &DeviceData, extent: vk::Extent2D) -> Option<Trails> {
        let path = std::env::var("SRL_CAPTURE_TRAILS").ok().filter(|p| !p.is_empty())?;
        if crate::config::CONFIG.viewfinder {
            return Trails::create(dd, extent, Paths::none()).map_err(|e| log!("trails: left out: {e}")).ok();
        }
        let made = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| parse(&t)).and_then(|p| {
            let n: usize = p.runners.iter().map(|r| r.points.len()).sum();
            log!("trails: {} runners, {n} points, {:?} (from {path})", p.runners.len(), p.style);
            Trails::create(dd, extent, p)
        });
        made.map_err(|e| log!("trails: left out: {e}")).ok()
    }

    unsafe fn create(dd: &DeviceData, extent: vk::Extent2D, paths: Paths) -> Result<Trails, String> {
        let d = &dd.d;
        let ((buf, mem), bases) = upload(dd, &paths)?;
        let image = d
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(FORMAT)
                    .extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED),
                None,
            )
            .map_err(err)?;
        let memory = memory(dd, d.get_image_memory_requirements(image), vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        d.bind_image_memory(image, memory, 0).map_err(err)?;
        let range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let view = d
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(FORMAT)
                    .subresource_range(range),
                None,
            )
            .map_err(err)?;
        let attachment = [vk::AttachmentDescription::default()
            .format(FORMAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let colour_ref =
            [vk::AttachmentReference::default().attachment(0).layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpass = [vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&colour_ref)];
        let pass = d
            .create_render_pass(&vk::RenderPassCreateInfo::default().attachments(&attachment).subpasses(&subpass), None)
            .map_err(err)?;
        let framebuffer = d
            .create_framebuffer(
                &vk::FramebufferCreateInfo::default()
                    .render_pass(pass)
                    .attachments(std::slice::from_ref(&view))
                    .width(extent.width)
                    .height(extent.height)
                    .layers(1),
                None,
            )
            .map_err(err)?;
        let binding = |i, ty, stage| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(1)
                .stage_flags(stage)
        };
        let frag = vk::ShaderStageFlags::FRAGMENT;
        let bindings = [
            binding(0, vk::DescriptorType::SAMPLED_IMAGE, frag),
            binding(1, vk::DescriptorType::SAMPLED_IMAGE, frag),
            // Tags read their texels in the fragment stage.
            binding(2, vk::DescriptorType::STORAGE_BUFFER, vk::ShaderStageFlags::VERTEX | frag),
        ];
        let set_layout = d
            .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None)
            .map_err(err)?;
        let push = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::VERTEX | frag).size(PUSH)];
        let layout = d
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(std::slice::from_ref(&set_layout))
                    .push_constant_ranges(&push),
                None,
            )
            .map_err(err)?;
        let module = |spv: &[u8]| -> Result<vk::ShaderModule, String> {
            let spv = ash::util::read_spv(&mut std::io::Cursor::new(spv)).map_err(|e| e.to_string())?;
            d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spv), None).map_err(err)
        };
        let vs = module(include_bytes!(concat!(env!("OUT_DIR"), "/vs.spv")))?;
        let vs_tag = module(include_bytes!(concat!(env!("OUT_DIR"), "/vs_tag.spv")))?;
        let mut pipes = [vk::Pipeline::null(); 4];
        for (i, (spv, entry)) in [
            (&include_bytes!(concat!(env!("OUT_DIR"), "/fs_ms.spv"))[..], c"fs_ms"),
            (&include_bytes!(concat!(env!("OUT_DIR"), "/fs_one.spv"))[..], c"fs_one"),
            (&include_bytes!(concat!(env!("OUT_DIR"), "/fs_tag_ms.spv"))[..], c"fs_tag_ms"),
            (&include_bytes!(concat!(env!("OUT_DIR"), "/fs_tag_one.spv"))[..], c"fs_tag_one"),
        ]
        .into_iter()
        .enumerate()
        {
            let fs = module(spv)?;
            let (v, v_entry) = if i < 2 { (vs, c"vs") } else { (vs_tag, c"vs_tag") };
            pipes[i] = pipeline(d, pass, layout, extent, (v, v_entry), fs, entry, i >= 2);
            d.destroy_shader_module(fs, None);
        }
        d.destroy_shader_module(vs, None);
        d.destroy_shader_module(vs_tag, None);
        if pipes.contains(&vk::Pipeline::null()) {
            return Err("the trails' pipelines couldn't be made".into());
        }
        let sizes = [
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: 8 },
            vk::DescriptorPoolSize { ty: vk::DescriptorType::STORAGE_BUFFER, descriptor_count: 4 },
        ];
        let desc_pool = d
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .max_sets(4)
                    .pool_sizes(&sizes),
                None,
            )
            .map_err(err)?;
        Ok(Trails {
            paths,
            bases,
            image,
            memory,
            view,
            buffer: (buf, mem),
            pass,
            framebuffer,
            set_layout,
            layout,
            pipes,
            desc_pool,
            set: None,
            extent,
            drawn: 0,
            loaded: 0,
        })
    }

    /// Other paths in place of these (the viewfinder's file written again); the picture stays, so the blend's
    /// sets reading it stay good. The device must be idle.
    pub(super) unsafe fn replace(&mut self, dd: &DeviceData, paths: Paths) -> Result<(), String> {
        let (buffer, bases) = upload(dd, &paths)?;
        let d = &dd.d;
        if let Some((_, view, set)) = self.set.take() {
            let _ = d.free_descriptor_sets(self.desc_pool, &[set]);
            d.destroy_image_view(view, None);
        }
        d.destroy_buffer(self.buffer.0, None);
        d.free_memory(self.buffer.1, None);
        (self.buffer, self.bases, self.paths) = (buffer, bases, paths);
        Ok(())
    }

    /// Video seconds to the clip's game seconds, as the file's `times` say.
    pub(crate) fn game_at(&self, video: f64) -> f64 {
        self.paths.game_at(video)
    }

    /// The set reading `depth` (a view made for it) and the paths.
    unsafe fn set_for(&mut self, d: &ash::Device, depth: &DepthImage, ms: bool) -> Result<vk::DescriptorSet, String> {
        if let Some((img, _, set)) = self.set
            && img == depth.image.as_raw()
        {
            return Ok(set);
        }
        if let Some((_, view, set)) = self.set.take() {
            let _ = d.free_descriptor_sets(self.desc_pool, &[set]);
            d.destroy_image_view(view, None);
        }
        let range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::DEPTH).level_count(1).layer_count(1);
        let view = d
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(depth.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(depth.format)
                    .subresource_range(range),
                None,
            )
            .map_err(err)?;
        let set = d
            .allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.desc_pool)
                    .set_layouts(std::slice::from_ref(&self.set_layout)),
            )
            .map_err(err)?[0];
        let image_info = [vk::DescriptorImageInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)];
        let buffer_info = [vk::DescriptorBufferInfo::default().buffer(self.buffer.0).range(vk::WHOLE_SIZE)];
        d.update_descriptor_sets(
            &[
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(if ms { 0 } else { 1 })
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&image_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(&buffer_info),
            ],
            &[],
        );
        self.set = Some((depth.image.as_raw(), view, set));
        Ok(set)
    }

    /// Records the trails of the game frame at `game` seconds since the clip's
    /// start into the picture, in `cmd` before the blend reads it. False
    /// (nothing recorded) with no runners, while the game's depth hasn't been
    /// copied or the camera isn't known: the frame then goes without.
    pub(crate) unsafe fn record(
        &mut self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        game: f64,
        view: &View,
    ) -> Result<bool, String> {
        if self.paths.runners.is_empty() {
            return Ok(false);
        }
        let Some(depth) = crate::depth::snapshot_depth()
            .filter(|s| s.layout == vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL && s.extent == self.extent)
        else {
            return Ok(false);
        };
        if view.fov.is_none() {
            return Ok(false);
        }
        let ms = depth.samples != vk::SampleCountFlags::TYPE_1;
        let set = self.set_for(d, &depth, ms)?;
        // The depth copy was written by a transfer; the last frame's blend read the picture.
        let deps = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)];
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            vk::DependencyFlags::empty(),
            &deps,
            &[],
            &[],
        );
        let clear = [vk::ClearValue { color: vk::ClearColorValue { float32: [0.0; 4] } }];
        d.cmd_begin_render_pass(
            cmd,
            &vk::RenderPassBeginInfo::default()
                .render_pass(self.pass)
                .framebuffer(self.framebuffer)
                .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: self.extent })
                .clear_values(&clear),
            vk::SubpassContents::INLINE,
        );
        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes[if ms { 0 } else { 1 }]);
        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[set], &[]);
        let cam = camera(view, self.extent.width, self.extent.height);
        let s = self.paths.style;
        let lines = s.flags & 8 == 0;
        for (r, &(points, jumps, _)) in self.paths.runners.iter().zip(&self.bases).filter(|_| lines) {
            let head = r.head0 + game * r.rate as f64;
            // "All of it" fades over what has been run so far.
            let behind = s.behind.min((head.max(0.0) / r.rate as f64) as f32).max(0.05);
            let first = ((head - behind as f64 * r.rate as f64).floor() - 1.0).max(0.0) as u32;
            let last = ((head + s.ahead as f64 * r.rate as f64).ceil() + 1.0).min(r.points.len() as f64 - 1.0);
            let mut push = [0u8; PUSH as usize];
            let mut put = |at: usize, bytes: [u8; 4]| push[at..at + 4].copy_from_slice(&bytes);
            for (i, row) in cam.iter().enumerate() {
                for (j, v) in row.iter().enumerate() {
                    put(16 * i + 4 * j, v.to_ne_bytes());
                }
            }
            for (j, v) in r.colour.iter().enumerate() {
                put(64 + 4 * j, v.to_ne_bytes());
            }
            put(76, (self.extent.height as f32).to_ne_bytes());
            put(80, (head as f32).to_ne_bytes());
            put(84, points.to_ne_bytes());
            put(88, (r.points.len() as u32).to_ne_bytes());
            put(92, r.rate.to_ne_bytes());
            put(96, s.radius.to_ne_bytes());
            put(100, s.glow.to_ne_bytes());
            put(104, behind.to_ne_bytes());
            put(108, s.ahead.to_ne_bytes());
            put(112, s.flags.to_ne_bytes());
            put(116, s.slow.to_ne_bytes());
            put(120, s.fast.to_ne_bytes());
            put(124, s.ring.to_ne_bytes());
            let stages = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
            if last > first as f64 {
                d.cmd_push_constants(cmd, self.layout, stages, 0, &push);
                d.cmd_draw(cmd, 6, last as u32 - first, 0, first);
            }
            if s.ring > 0.0 && !r.jumps.is_empty() {
                push[84..88].copy_from_slice(&jumps.to_ne_bytes());
                push[112..116].copy_from_slice(&(s.flags | 4).to_ne_bytes());
                d.cmd_push_constants(cmd, self.layout, stages, 0, &push);
                d.cmd_draw(cmd, 6, r.jumps.len() as u32, 0, 0);
            }
        }
        // Name tags over the lines (laid over, not joined by MAX), each where its runner is now.
        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes[if ms { 2 } else { 3 }]);
        for (r, &(_, _, base)) in self.paths.runners.iter().zip(&self.bases) {
            let (Some(tag), false) = (&r.tag, r.points.is_empty()) else { continue };
            let at = point_at(&r.points, r.head0 + game * r.rate as f64);
            let anchor = [at[0], at[1], at[2] + tag.dz];
            // Not one's own: the player's view sits in that runner's head.
            let d2: f32 = (0..3).map(|i| (anchor[i] - view.origin[i]).powi(2)).sum();
            if d2 < 64.0 * 64.0 {
                continue;
            }
            let mut push = [0u8; PUSH as usize];
            let mut put = |at: usize, bytes: [u8; 4]| push[at..at + 4].copy_from_slice(&bytes);
            for (i, row) in cam.iter().enumerate() {
                for (j, v) in row.iter().enumerate() {
                    put(16 * i + 4 * j, v.to_ne_bytes());
                }
            }
            for (j, v) in anchor.iter().enumerate() {
                put(64 + 4 * j, v.to_ne_bytes());
            }
            put(76, (self.extent.height as f32).to_ne_bytes());
            // Coloured by place: that place's picture, after its own.
            let base = base + tag.picture_at(game) as u32 * tag.w * tag.h;
            put(84, base.to_ne_bytes());
            put(88, tag.w.to_ne_bytes());
            put(96, (tag.w as f32).to_ne_bytes());
            put(100, (tag.h as f32).to_ne_bytes());
            put(112, 8u32.to_ne_bytes());
            d.cmd_push_constants(
                cmd,
                self.layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                &push,
            );
            d.cmd_draw(cmd, 6, 1, 0, 0);
        }
        d.cmd_end_render_pass(cmd);
        let done = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)];
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &done,
            &[],
            &[],
        );
        self.drawn += 1;
        Ok(true)
    }

    pub(crate) unsafe fn destroy(self, d: &ash::Device) {
        if let Some((_, view, _)) = self.set {
            d.destroy_image_view(view, None);
        }
        d.destroy_descriptor_pool(self.desc_pool, None);
        for p in self.pipes {
            d.destroy_pipeline(p, None);
        }
        d.destroy_pipeline_layout(self.layout, None);
        d.destroy_descriptor_set_layout(self.set_layout, None);
        d.destroy_framebuffer(self.framebuffer, None);
        d.destroy_render_pass(self.pass, None);
        d.destroy_image_view(self.view, None);
        d.destroy_image(self.image, None);
        d.free_memory(self.memory, None);
        d.destroy_buffer(self.buffer.0, None);
        d.free_memory(self.buffer.1, None);
    }
}

/// The buffer: every runner's points, then its jumps (two vec4s each), then its tag's texels; where each starts.
#[allow(clippy::type_complexity)]
unsafe fn upload(
    dd: &DeviceData,
    paths: &Paths,
) -> Result<((vk::Buffer, vk::DeviceMemory), Vec<(u32, u32, u32)>), String> {
    let d = &dd.d;
    let mut words: Vec<[f32; 4]> = vec![];
    let mut bases = vec![];
    for r in &paths.runners {
        let p = words.len() as u32;
        words.extend(&r.points);
        let j = words.len() as u32;
        for k in &r.jumps {
            words.push([k[0], k[1], k[2], k[3]]);
            words.push([k[4], 0.0, 0.0, 0.0]);
        }
        let t = words.len() as u32;
        if let Some(tag) = &r.tag {
            words.extend(&tag.texels);
            for p in &tag.by_place {
                words.extend(p);
            }
        }
        bases.push((p, j, t));
    }
    words.push([0.0; 4]);
    let size = (words.len() * 16) as u64;
    let buf = d
        .create_buffer(&vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::STORAGE_BUFFER), None)
        .map_err(err)?;
    let mem = memory(
        dd,
        d.get_buffer_memory_requirements(buf),
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    d.bind_buffer_memory(buf, mem, 0).map_err(err)?;
    let ptr = d.map_memory(mem, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(err)? as *mut [f32; 4];
    std::ptr::copy_nonoverlapping(words.as_ptr(), ptr, words.len());
    d.unmap_memory(mem);
    Ok(((buf, mem), bases))
}

/// Where a runner is at point index `head` (with its fraction), held at the ends.
fn point_at(points: &[[f32; 4]], head: f64) -> [f32; 3] {
    let last = points.len() - 1;
    let t = head.clamp(0.0, last as f64);
    let i = (t.floor() as usize).min(last.saturating_sub(1));
    let (a, b, f) = (points[i], points[(i + 1).min(last)], (t - i as f64) as f32);
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

/// The trails' graphics pipeline: triangles, no depth test (trail.wgsl tests
/// against the game's depth itself), joined by MAX; name tags (`over`) are
/// laid over what is there instead (premultiplied).
#[allow(clippy::too_many_arguments)]
unsafe fn pipeline(
    d: &ash::Device,
    pass: vk::RenderPass,
    layout: vk::PipelineLayout,
    extent: vk::Extent2D,
    (vs, vs_entry): (vk::ShaderModule, &CStr),
    fs: vk::ShaderModule,
    entry: &CStr,
    over: bool,
) -> vk::Pipeline {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(vs).name(vs_entry),
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(fs).name(entry),
    ];
    let vertex = vk::PipelineVertexInputStateCreateInfo::default();
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = [vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: extent.width as f32,
        height: extent.height as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    }];
    let scissor = [vk::Rect2D { offset: vk::Offset2D::default(), extent }];
    let viewports = vk::PipelineViewportStateCreateInfo::default().viewports(&viewport).scissors(&scissor);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let samples = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let (dst, op) = if over {
        (vk::BlendFactor::ONE_MINUS_SRC_ALPHA, vk::BlendOp::ADD)
    } else {
        (vk::BlendFactor::ONE, vk::BlendOp::MAX)
    };
    let blend = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(dst)
        .color_blend_op(op)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(dst)
        .alpha_blend_op(op)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blending = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex)
        .input_assembly_state(&assembly)
        .viewport_state(&viewports)
        .rasterization_state(&raster)
        .multisample_state(&samples)
        .color_blend_state(&blending)
        .layout(layout)
        .render_pass(pass)
        .subpass(0);
    match d.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) {
        Ok(p) => p[0],
        Err((_, e)) => {
            log!("trails: pipeline {entry:?}: {e}");
            vk::Pipeline::null()
        }
    }
}
