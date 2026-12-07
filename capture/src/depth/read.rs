// The game's depth: reading it (and for a dump the frame) on the GPU at the present, ambient occlusion from it, and saving them as pictures.

use super::track::{self, DepthImage};
use super::{Depth, RING, buffer, err, gap, look};
use crate::DeviceData;
use crate::config::CONFIG;
use ash::vk::{self, Handle};

/// What a read of the depth is for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Read {
    /// The effects of a frame the video uses.
    Effects,
    /// Keeping the plain frame (overcast.wgsl `plain_keep`).
    Plain,
    /// Saving the depth and the frame as pictures.
    Dump,
}

impl Depth {
    unsafe fn view(&mut self, d: &ash::Device, img: &DepthImage) -> Result<vk::ImageView, String> {
        if let Some(v) = self.views.get(&img.image.as_raw()) {
            return Ok(*v);
        }
        let range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::DEPTH).level_count(1).layer_count(1);
        let v = d
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(img.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(img.format)
                    .subresource_range(range),
                None,
            )
            .map_err(err)?;
        self.views.insert(img.image.as_raw(), v);
        Ok(v)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn set(
        &mut self,
        d: &ash::Device,
        depth: vk::ImageView,
        ms: bool,
        layout: vk::ImageLayout,
        frame: vk::ImageView,
        buf: vk::Buffer,
        sky_depth: vk::ImageView,
    ) -> Result<vk::DescriptorSet, String> {
        let k = (depth.as_raw(), frame.as_raw(), buf.as_raw(), layout.as_raw(), sky_depth.as_raw());
        if let Some(s) = self.sets.get(&k) {
            return Ok(*s);
        }
        let set = d
            .allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.desc_pool)
                    .set_layouts(std::slice::from_ref(&self.set_layout)),
            )
            .map_err(err)?[0];
        let depth_info = [vk::DescriptorImageInfo::default().image_view(depth).image_layout(layout)];
        let sky_depth_info = [vk::DescriptorImageInfo::default().image_view(sky_depth).image_layout(layout)];
        let frame_info = [vk::DescriptorImageInfo::default()
            .image_view(frame)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let buf_info = [vk::DescriptorBufferInfo::default().buffer(buf).range(vk::WHOLE_SIZE)];
        // Without ambient occlusion nothing writes binding 4; it gets a valid buffer all the same.
        let ao_info =
            [vk::DescriptorBufferInfo::default().buffer(self.look_buffer().unwrap_or(buf)).range(vk::WHOLE_SIZE)];
        // Without weather nothing reads binding 5; it too gets a valid buffer.
        let sky_info =
            [vk::DescriptorBufferInfo::default().buffer(self.sky_buffer().unwrap_or(buf)).range(vk::WHOLE_SIZE)];
        let write = |b, ty| vk::WriteDescriptorSet::default().dst_set(set).dst_binding(b).descriptor_type(ty);
        d.update_descriptor_sets(
            &[
                write(if ms { 0 } else { 1 }, vk::DescriptorType::SAMPLED_IMAGE).image_info(&depth_info),
                write(2, vk::DescriptorType::STORAGE_BUFFER).buffer_info(&buf_info),
                write(3, vk::DescriptorType::SAMPLED_IMAGE).image_info(&frame_info),
                write(4, vk::DescriptorType::STORAGE_BUFFER).buffer_info(&ao_info),
                write(5, vk::DescriptorType::STORAGE_BUFFER).buffer_info(&sky_info),
                write(if ms { 6 } else { 7 }, vk::DescriptorType::SAMPLED_IMAGE).image_info(&sky_depth_info),
            ],
            &[],
        );
        self.sets.insert(k, set);
        Ok(set)
    }

    /// Reads `img` (and, for a dump, the presented frame) on the GPU and
    /// works out the effects from it, keeps the plain frame, or saves it; timed.
    pub(super) unsafe fn read(
        &mut self,
        dd: &DeviceData,
        queue: vk::Queue,
        img: &DepthImage,
        frame: (vk::Image, vk::ImageView),
        what: Read,
    ) -> Result<(), String> {
        let (dump, plain) = (what == Read::Dump, what == Read::Plain);
        let d = &dd.d;
        let (w, h) = (img.extent.width, img.extent.height);
        let size = w as u64 * h as u64 * 8;
        let buf = if dump {
            if self.host.is_none() {
                // 32 bytes more for the followed values (logged with the dump).
                let (b, m) = buffer(dd, size + 48, true)?;
                let p = d.map_memory(m, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(err)?;
                self.host = Some((b, m, p as *mut f32));
            }
            self.host.unwrap().0
        } else {
            if self.gpu.is_none() {
                self.gpu = Some(buffer(dd, size, false)?);
            }
            self.gpu.unwrap().0
        };
        // Sampling needs a read-only layout; GENERAL works as it is.
        let read_layout = match img.layout {
            vk::ImageLayout::GENERAL | vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL => img.layout,
            _ => vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
        };
        let ms = img.samples != vk::SampleCountFlags::TYPE_1;
        let view = self.view(d, img)?;
        // The 3D skybox's depth when this frame's was copied and matches the
        // scene's; else the scene's own, in which no scenery is found.
        let sky = super::sky_depth()
            .filter(|s| super::track::sky_fresh() && s.extent == img.extent && s.samples == img.samples)
            .filter(|s| s.format == img.format && s.layout == read_layout);
        let sky_view = match sky {
            Some(s) => self.view(d, &s)?,
            None => view,
        };
        let set = self.set(d, view, ms, read_layout, frame.1, buf, sky_view)?;

        let slot = (self.reads as usize) % RING;
        let (cmd, fence, used) = self.ring[slot];
        if used {
            d.wait_for_fences(&[fence], true, u64::MAX).map_err(err)?;
            d.reset_fences(&[fence]).map_err(err)?;
            let mut ts = [0u64; 2];
            if d.get_query_pool_results(self.queries, 2 * slot as u32, &mut ts, vk::QueryResultFlags::TYPE_64).is_ok() {
                let ns = ts[1].wrapping_sub(ts[0]) as f64 * dd.timestamp_period as f64;
                self.gpu_ns += ns;
                self.gpu_max_ns = self.gpu_max_ns.max(ns);
            }
        }
        self.ring[slot].2 = true;
        self.reads += 1;

        let aspect = if track::has_stencil(img.format) {
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
        } else {
            vk::ImageAspectFlags::DEPTH
        };
        let depth_barrier = |old, new, src, dst| {
            vk::ImageMemoryBarrier::default()
                .old_layout(old)
                .new_layout(new)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(img.image)
                .subresource_range(
                    vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1),
                )
        };
        let frame_barrier = |old, new, src, dst| {
            vk::ImageMemoryBarrier::default()
                .old_layout(old)
                .new_layout(new)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(frame.0)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                )
        };
        let (mw, mr) = (vk::AccessFlags::MEMORY_WRITE, vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE);
        let mut to_read = vec![depth_barrier(img.layout, read_layout, mw, vk::AccessFlags::SHADER_READ)];
        let mut back = vec![depth_barrier(read_layout, img.layout, vk::AccessFlags::empty(), mr)];
        // Ambient occlusion works at half resolution, the others too: the
        // distance is read for them there. The haze's auto colour follows the sky's and the far scene's.
        let half = !dump && self.look.is_some();
        let sky = half && look::LOOK.haze.as_ref().is_some_and(|h| h.colour.is_none());
        // The weather reads the frame's colour too (the snow's light, the plain frame's).
        if dump || sky || (half && look::LOOK.weather.is_some()) {
            to_read.push(frame_barrier(
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                mw,
                vk::AccessFlags::SHADER_READ,
            ));
            back.push(frame_barrier(
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::AccessFlags::empty(),
                vk::AccessFlags::empty(),
            ));
        }
        let all = vk::PipelineStageFlags::ALL_COMMANDS;
        let compute = vk::PipelineStageFlags::COMPUTE_SHADER;
        d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()).map_err(err)?;
        d.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )
        .map_err(err)?;
        d.cmd_reset_query_pool(cmd, self.queries, 2 * slot as u32, 2);
        if half && !self.look_zeroed {
            d.cmd_fill_buffer(cmd, self.look.unwrap().0, 0, vk::WHOLE_SIZE, 0);
            self.look_zeroed = true;
        }
        // The gap fill's camera motion since the present before, for `look_at`.
        if half && look::LOOK.gap {
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            let words = gap::header(&self.view, self.before.as_ref(), w, h);
            let bytes: Vec<u8> = words.iter().flat_map(|v| v.to_ne_bytes()).collect();
            d.cmd_update_buffer(cmd, self.look.unwrap().0, look::LOOK.gap_base(points) * 16, &bytes);
        }
        // Where the players stand, for the settled snow to leave them out.
        if half && look::LOOK.weather.is_some() {
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            let bytes: Vec<u8> = self.view.players.words().iter().flat_map(|v| v.to_ne_bytes()).collect();
            d.cmd_update_buffer(cmd, self.look.unwrap().0, look::LOOK.players_at(points) * 16, &bytes);
        }
        // The settled snow: worked out whole on a video frame's first blended
        // frame and kept with its camera, carried from it on the others (its
        // place in the map doesn't move; only what the camera sees does).
        let mut snow = super::params::SnowPass::Whole;
        let snow_due = self.recorded && look::LOOK.weather.is_some();
        if !snow_due {
            self.snow_kept = false;
        } else if half && !plain && CONFIG.blur_frames > 1 {
            match self.phase {
                Some(0) => {
                    let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
                    let words = super::plain::camera(&self.view, w, h);
                    let bytes: Vec<u8> = words.iter().flat_map(|v| v.to_ne_bytes()).collect();
                    d.cmd_update_buffer(cmd, self.look.unwrap().0, look::LOOK.snow_keep_at(points) * 16, &bytes);
                    self.snow_kept = true;
                    snow = super::params::SnowPass::Keep;
                }
                Some(k) if k < CONFIG.blur_frames && self.snow_kept => snow = super::params::SnowPass::Carry,
                _ => self.snow_kept = false,
            }
        }
        // The plain frame's camera and distances, for the frames after to find
        // its colours: the next frame's, one game step later (overcast.wgsl
        // `plain_keep`).
        let plain_due = !plain && half && self.plain_camera_due;
        if plain {
            self.plain_camera_due = true;
        } else if half && self.plain_camera_due {
            self.plain_camera_due = false;
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            let words = super::plain::camera(&self.view, w, h);
            let bytes: Vec<u8> = words.iter().flat_map(|v| v.to_ne_bytes()).collect();
            d.cmd_update_buffer(cmd, self.look.unwrap().0, look::LOOK.plain_camera_at(points) * 16, &bytes);
        }
        // The game's frame is finished before the clock starts, so the time is
        // the read alone, layout changes included.
        let mem = [vk::MemoryBarrier::default().src_access_mask(mw).dst_access_mask(mr)];
        d.cmd_pipeline_barrier(cmd, all, all, vk::DependencyFlags::empty(), &mem, &[], &[]);
        d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.queries, 2 * slot as u32);
        if let (true, Some((look, _)), Some((host, ..))) = (dump, self.look, self.host) {
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            let region = vk::BufferCopy { src_offset: points * 16, dst_offset: size, size: 48 };
            d.cmd_copy_buffer(cmd, look, host, &[region]);
        }
        d.cmd_pipeline_barrier(cmd, all, compute, vk::DependencyFlags::empty(), &[], &[], &to_read);
        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes[if ms { 0 } else { 1 }]);
        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[set], &[]);
        self.look_frames += 1;
        // Falling snow and rain's camera, rain's pulled toward the shutter's middle.
        let falling =
            look::now().weather.as_ref().and_then(|w| w.falling.clone()).filter(|_| half && !plain && self.recorded);
        let phase = self.phase.filter(|p| *p < CONFIG.blur_frames);
        // The Christmas lights twinkle by the same moment.
        let lights = look::now().weather.as_ref().is_some_and(|w| w.lights > 0.0) && half && !plain && self.recorded;
        let timed = (falling.is_some() || lights).then(|| {
            let shutter = if falling.as_ref().is_some_and(|f| f.rain) { super::falling::RAIN_SHUTTER } else { 1.0 };
            self.fall.camera(&self.view, self.before.as_ref(), phase, CONFIG.blur_frames, shutter)
        });
        let fall = timed.filter(|_| falling.is_some());
        let params = super::params::params(&super::params::Frame {
            w,
            h,
            colour: dump,
            half,
            count: self.look_frames,
            srgb: self.srgb,
            view: self.view,
            progress: CONFIG.frames.map(|n| self.recorded_reads as f32 / (n * CONFIG.blur_frames).max(1) as f32),
            plain_due,
            fall,
            time: timed.map_or(0.0, |t| t.time),
            snow,
        });
        d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::COMPUTE, 0, &params);
        let (gw, gh) = if half { (w.div_ceil(2), h.div_ceil(2)) } else { (w, h) };
        d.cmd_dispatch(cmd, gw.div_ceil(8), gh.div_ceil(8), 1);
        if plain {
            let written = [vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ)];
            d.cmd_pipeline_barrier(cmd, compute, compute, vk::DependencyFlags::empty(), &written, &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes[4]);
            d.cmd_dispatch(cmd, gw.div_ceil(8), gh.div_ceil(8), 1);
        } else if half {
            let written = [vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ)];
            d.cmd_pipeline_barrier(cmd, compute, compute, vk::DependencyFlags::empty(), &written, &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes[2]);
            d.cmd_dispatch(cmd, 1, 1, 1);
            d.cmd_pipeline_barrier(cmd, compute, compute, vk::DependencyFlags::empty(), &written, &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes[3]);
            d.cmd_dispatch(cmd, gw.div_ceil(8), gh.div_ceil(8), 1);
            if snow_due {
                // The settled snow per pixel, from `look_at`'s points.
                d.cmd_pipeline_barrier(cmd, compute, compute, vk::DependencyFlags::empty(), &written, &[], &[]);
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes[5]);
                d.cmd_dispatch(cmd, gw.div_ceil(8), gh.div_ceil(8), 1);
            }
        }
        // For a dump the CPU reads the result, for the effects the recording's own pass.
        let host = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ | vk::AccessFlags::SHADER_READ)];
        d.cmd_pipeline_barrier(
            cmd,
            compute | vk::PipelineStageFlags::TRANSFER,
            all | vk::PipelineStageFlags::HOST,
            vk::DependencyFlags::empty(),
            &host,
            &[],
            &back,
        );
        d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.queries, 2 * slot as u32 + 1);
        d.end_command_buffer(cmd).map_err(err)?;
        let submit = vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cmd));
        d.queue_submit(queue, &[submit], fence).map_err(err)?;
        if dump {
            d.wait_for_fences(&[fence], true, u64::MAX).map_err(err)?;
            let data = std::slice::from_raw_parts(self.host.unwrap().2, (w * h * 2) as usize);
            self.save(img, data)?;
            if self.look.is_some() {
                let kept = std::slice::from_raw_parts(self.host.unwrap().2.add((w * h * 2) as usize), 12);
                log!(
                    "followed values before present {}: haze colour {:?} (linear, sky seen: {}), focus {:.0} units, \
                     sun on screen {:.3} {:.3} shown {:.2}",
                    self.presents,
                    &kept[..3],
                    kept[3],
                    1.0 / kept[4].max(1e-9),
                    kept[8],
                    kept[9],
                    kept[10]
                );
            }
        }
        Ok(())
    }

    /// Writes the depth as a greyscale picture (near white, far dark, sky
    /// black) and the frame as a colour one, next to the video.
    fn save(&self, img: &DepthImage, data: &[f32]) -> Result<(), String> {
        let (w, h) = (img.extent.width as usize, img.extent.height as usize);
        let (depth, frame) = data.split_at(w * h);
        let base = format!("{}.{}", CONFIG.out.as_ref().unwrap(), self.presents);
        // Roughly the distance (D3D9 projection, near plane small next to far).
        let dist = |d: f32| 1.0 / (1.0 - d.min(0.999_999)).max(1e-7);
        let mut sorted: Vec<f32> = depth.iter().copied().filter(|&d| d < 1.0).collect();
        sorted.sort_by(f32::total_cmp);
        let ones = depth.len() - sorted.len();
        let pick = |q: f64| sorted.get(((sorted.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(0.0);
        let (lo, hi) = (dist(pick(0.01)).ln(), dist(pick(0.99)).ln());
        log!(
            "depth dump at present {}: {:?} x{} {:?}, depth {}..{}, {:.1}% at 1.0 (cleared or sky), 1st/50th/99th percentile {} {} {}",
            self.presents,
            img.format,
            img.samples.as_raw(),
            img.layout,
            sorted.first().unwrap_or(&1.0),
            sorted.last().unwrap_or(&1.0),
            ones as f64 * 100.0 / depth.len() as f64,
            pick(0.01),
            pick(0.5),
            pick(0.99)
        );
        let mut pgm = format!("P5\n{w} {h}\n255\n").into_bytes();
        pgm.extend(depth.iter().map(|&d| {
            if d >= 1.0 {
                return 0;
            }
            let t = ((dist(d).ln() - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
            (255.0 - 235.0 * t) as u8
        }));
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for c in frame {
            ppm.extend_from_slice(&c.to_bits().to_le_bytes()[..3]);
        }
        let name = self.dump_name;
        std::fs::write(format!("{base}.{name}.pgm"), pgm).map_err(|e| e.to_string())?;
        let raw: Vec<u8> = depth.iter().flat_map(|d| d.to_le_bytes()).collect();
        std::fs::write(format!("{base}.{name}.f32"), raw).map_err(|e| e.to_string())?;
        if name == "depth" {
            std::fs::write(format!("{base}.colour.ppm"), ppm).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
