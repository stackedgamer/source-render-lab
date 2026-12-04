// The GPU objects a recording needs: the compute pipelines, the frame slots, the blend buffer and per-image descriptor sets.

use crate::capture::{SLOTS, Slot};
use crate::{DeviceData, Swapchain};
use ash::vk::{self, Handle};
use std::ffi::{CStr, c_void};

/// Size of the shaders' `Params`.
pub(crate) const PARAMS_SIZE: u32 = 100;

/// The compute pipelines and what they share.
pub(crate) struct Pipelines {
    pub set_layout: vk::DescriptorSetLayout,
    pub layout: vk::PipelineLayout,
    /// Presented frame to NV12 (no blur).
    pub direct: vk::Pipeline,
    /// Motion blur: presented frame into the blend buffer, and that buffer to NV12.
    pub accumulate: vk::Pipeline,
    pub resolve: vk::Pipeline,
    /// Depth of field on the blend buffer, before `resolve`.
    pub dof_down: vk::Pipeline,
    pub dof_gather: vk::Pipeline,
    /// Light shafts on the blend buffer, before `resolve`.
    pub shafts: [vk::Pipeline; 3],
    /// Bounced light on the blend buffer, before `resolve`.
    pub bounce: [vk::Pipeline; 3],
    pub desc_pool: vk::DescriptorPool,
}

fn err(e: vk::Result) -> String {
    e.to_string()
}

impl Pipelines {
    pub unsafe fn create(d: &ash::Device) -> Result<Self, String> {
        let binding = |i, ty| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        };
        let bindings = [
            binding(0, vk::DescriptorType::SAMPLED_IMAGE),
            binding(1, vk::DescriptorType::STORAGE_BUFFER),
            binding(2, vk::DescriptorType::STORAGE_BUFFER),
            binding(3, vk::DescriptorType::STORAGE_BUFFER),
            binding(4, vk::DescriptorType::STORAGE_BUFFER),
            binding(5, vk::DescriptorType::SAMPLED_IMAGE),
            binding(6, vk::DescriptorType::STORAGE_BUFFER),
        ];
        let set_layout = d
            .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None)
            .map_err(err)?;
        let push = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::COMPUTE).size(PARAMS_SIZE)];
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
        let direct = pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/main.spv")), c"main")?;
        let accumulate = pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/accumulate.spv")), c"accumulate")?;
        let resolve = pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/resolve.spv")), c"resolve")?;
        let dof_down = pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/dof_down.spv")), c"dof_down")?;
        let dof_gather = pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/dof_gather.spv")), c"dof_gather")?;
        let shafts = [
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/shaft_mask.spv")), c"shaft_mask")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/shaft_long.spv")), c"shaft_long")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/shaft_short.spv")), c"shaft_short")?,
        ];
        let sizes = [
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: 128 },
            vk::DescriptorPoolSize { ty: vk::DescriptorType::STORAGE_BUFFER, descriptor_count: 256 },
        ];
        let desc_pool = d
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .max_sets(64)
                    .pool_sizes(&sizes),
                None,
            )
            .map_err(err)?;
        let bounce = [
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/bounce_down.spv")), c"bounce_down")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/bounce_gather.spv")), c"bounce_gather")?,
            pipeline(include_bytes!(concat!(env!("OUT_DIR"), "/bounce_smooth.spv")), c"bounce_smooth")?,
        ];
        Ok(Pipelines {
            set_layout,
            layout,
            direct,
            accumulate,
            resolve,
            dof_down,
            dof_gather,
            shafts,
            bounce,
            desc_pool,
        })
    }

    /// The descriptor set for swapchain image `index` and slot `slot_index`,
    /// made on first use. Frames that are only blended don't write to a slot
    /// and use slot 0's set.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn frame_set(
        &self,
        d: &ash::Device,
        sc: &mut Swapchain,
        index: usize,
        slot_index: usize,
        slot: &Slot,
        blend: Option<(vk::Buffer, vk::DeviceMemory)>,
        look: Option<vk::Buffer>,
        dof: Option<vk::Buffer>,
        trails: Option<vk::ImageView>,
        tone: Option<vk::Buffer>,
    ) -> Result<vk::DescriptorSet, String> {
        if sc.sets.len() != sc.images.len() {
            sc.sets = vec![[vk::DescriptorSet::null(); SLOTS]; sc.images.len()];
        }
        if sc.sets[index][slot_index] == vk::DescriptorSet::null() {
            let set = d
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(self.desc_pool)
                        .set_layouts(std::slice::from_ref(&self.set_layout)),
                )
                .map_err(err)?[0];
            let image_info = [vk::DescriptorImageInfo::default()
                .image_view(sc.views[index])
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let buffer_info = [vk::DescriptorBufferInfo::default().buffer(slot.buf).range(vk::WHOLE_SIZE)];
            // Without blur nothing reads binding 2, but the shader module names
            // it, so it gets a valid buffer all the same.
            let blend_info = [vk::DescriptorBufferInfo::default()
                .buffer(blend.map_or(slot.buf, |(buf, _)| buf))
                .range(vk::WHOLE_SIZE)];
            // The depth's effects (depth.rs) are off unless asked for: bindings 3 and 4 are then never read.
            let look_info =
                [vk::DescriptorBufferInfo::default().buffer(look.unwrap_or(slot.buf)).range(vk::WHOLE_SIZE)];
            let dof_info = [vk::DescriptorBufferInfo::default().buffer(dof.unwrap_or(slot.buf)).range(vk::WHOLE_SIZE)];
            // Path trails (trails.rs): without them binding 5 is never read, the frame stands in.
            let trail_info = [vk::DescriptorImageInfo::default()
                .image_view(trails.unwrap_or(sc.views[index]))
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            // The colour (tone.rs): without it binding 6 is never read.
            let tone_info =
                [vk::DescriptorBufferInfo::default().buffer(tone.unwrap_or(slot.buf)).range(vk::WHOLE_SIZE)];
            d.update_descriptor_sets(
                &[
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&image_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&buffer_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&blend_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(3)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&look_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(4)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&dof_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(5)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&trail_info),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(6)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&tone_info),
                ],
                &[],
            );
            sc.sets[index][slot_index] = set;
        }
        Ok(sc.sets[index][slot_index])
    }

    /// Frees descriptor sets made for a swapchain that is going away.
    pub unsafe fn forget_swapchain(&self, d: &ash::Device, sc: &mut Swapchain) {
        let sets: Vec<_> = sc.sets.drain(..).flatten().filter(|s| *s != vk::DescriptorSet::null()).collect();
        if !sets.is_empty() {
            let _ = d.free_descriptor_sets(self.desc_pool, &sets);
        }
    }

    pub unsafe fn destroy(&self, d: &ash::Device) {
        d.destroy_descriptor_pool(self.desc_pool, None);
        for p in [self.direct, self.accumulate, self.resolve, self.dof_down, self.dof_gather]
            .into_iter()
            .chain(self.shafts)
            .chain(self.bounce)
        {
            d.destroy_pipeline(p, None);
        }
        d.destroy_pipeline_layout(self.layout, None);
        d.destroy_descriptor_set_layout(self.set_layout, None);
    }
}

/// `count` command buffers from `pool`, ready for the layer's own submits.
pub(crate) unsafe fn command_buffers(
    dd: &DeviceData,
    pool: vk::CommandPool,
    count: usize,
) -> Result<Vec<vk::CommandBuffer>, String> {
    let cmds =
        dd.d.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(count as u32),
        )
        .map_err(err)?;
    for cmd in &cmds {
        // Command buffers we create need the loader's dispatch pointer.
        match dd.set_loader_data {
            Some(set) => {
                let _ = set(dd.handle, cmd.as_raw() as *mut c_void);
            }
            None => *(cmd.as_raw() as *mut usize) = crate::layer::key(dd.handle),
        }
    }
    Ok(cmds)
}

/// A slot per command buffer: its fence and a host-visible buffer of `size`
/// bytes, mapped; or with `on_card` one in the card's own memory, not mapped
/// (`ptr` 0). Returns the memory's flags too (coherent or not).
pub(crate) unsafe fn slots(
    dd: &DeviceData,
    cmds: Vec<vk::CommandBuffer>,
    size: u64,
    on_card: bool,
) -> Result<(Vec<Slot>, vk::MemoryPropertyFlags), String> {
    let d = &dd.d;
    let props = &dd.mem_props;
    let mut slots = Vec::new();
    let mut mem_flags = vk::MemoryPropertyFlags::empty();
    for cmd in cmds {
        let fence = d.create_fence(&vk::FenceCreateInfo::default(), None).map_err(err)?;
        let buf = d
            .create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC),
                None,
            )
            .map_err(err)?;
        let req = d.get_buffer_memory_requirements(buf);
        let find = |want: vk::MemoryPropertyFlags| {
            (0..props.memory_type_count).find(|&i| {
                req.memory_type_bits & (1 << i) != 0 && props.memory_types[i as usize].property_flags.contains(want)
            })
        };
        // Cached memory makes CPU reads fast; uncached reads are very slow.
        let index = if on_card {
            find(vk::MemoryPropertyFlags::DEVICE_LOCAL).ok_or("no device-local memory")?
        } else {
            find(vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_CACHED)
                .or_else(|| find(vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT))
                .ok_or("no host-visible memory")?
        };
        mem_flags = props.memory_types[index as usize].property_flags;
        let mem = d
            .allocate_memory(
                &vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index),
                None,
            )
            .map_err(err)?;
        d.bind_buffer_memory(buf, mem, 0).map_err(err)?;
        let ptr = if on_card {
            0
        } else {
            d.map_memory(mem, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(err)? as usize
        };
        slots.push(Slot { cmd, fence, buf, mem, ptr });
    }
    Ok((slots, mem_flags))
}

/// A buffer on the GPU only of `size` bytes: motion blur's, the frames are
/// added into (RGBA f32 per pixel), depth of field's, the colour's (written by
/// the command buffer: `also` TRANSFER_DST).
pub(crate) unsafe fn gpu_buffer(
    dd: &DeviceData,
    size: u64,
    also: vk::BufferUsageFlags,
) -> Result<(vk::Buffer, vk::DeviceMemory), String> {
    let d = &dd.d;
    let props = &dd.mem_props;
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER | also;
    let buf = d.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None).map_err(err)?;
    let req = d.get_buffer_memory_requirements(buf);
    let index = (0..props.memory_type_count)
        .find(|&i| {
            req.memory_type_bits & (1 << i) != 0
                && props.memory_types[i as usize].property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or("no device-local memory")?;
    let mem = d
        .allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index), None)
        .map_err(err)?;
    d.bind_buffer_memory(buf, mem, 0).map_err(err)?;
    Ok((buf, mem))
}
