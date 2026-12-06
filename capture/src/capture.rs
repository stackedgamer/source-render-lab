//! The recording itself: GPU conversion to NV12, a few frames in flight, and a
//! writer thread that streams finished frames into ffmpeg.
//!
//! Per presented frame, on the game's thread:
//!   1. take a free slot (blocks while all slots are busy: backpressure),
//!   2. record a compute dispatch that converts the presented image to NV12
//!      into that slot's host-visible buffer, and submit it,
//!   3. after the real present, hand the slot to the writer thread.
//!
//! The writer waits for the slot's fence, writes the pixels into ffmpeg's
//! stdin and returns the slot. So the game, the GPU conversion and the encoder
//! all overlap, and frames still reach ffmpeg strictly in order.
//!
//! With motion blur (`SRL_CAPTURE_BLUR_MULT` = N > 1) the game presents N frames
//! per video frame. The first K of each N (K = N x exposure) are added to a
//! floating-point buffer on the GPU by a small compute pass of their own; the
//! Kth also converts the blended buffer to NV12 into a slot, as above. The
//! other N - K frames are presented untouched, or, with frame skipping, the
//! game covers their time with one long frame (presented untouched): a cycle
//! is then K + 1 presents.

use crate::config::CONFIG;
use crate::encoder::{self, WriterStats};
use crate::gpu_resources::{self, PARAMS_SIZE, Pipelines};
use crate::{DeviceData, Swapchain};
use ash::vk;
use std::{
    process::Child,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub const SLOTS: usize = 3;
/// Command buffers for motion blur's blend-only frames.
const RING: usize = 4;

#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub(crate) cmd: vk::CommandBuffer,
    pub(crate) fence: vk::Fence,
    pub(crate) buf: vk::Buffer,
    pub(crate) mem: vk::DeviceMemory,
    pub(crate) ptr: usize,
}

pub struct Capture {
    pub extent: vk::Extent2D,
    srgb: bool,
    pool: vk::CommandPool,
    pipes: Pipelines,
    /// Motion blur: the buffer frames are blended in (RGBA f32 per pixel);
    /// also without blur when depth of field needs it, one frame each.
    blend: Option<(vk::Buffer, vk::DeviceMemory)>,
    /// Depth of field's two half-resolution pictures (depth.rs, off by default).
    dof: Option<(vk::Buffer, vk::DeviceMemory)>,
    /// The colour's curves (tone.rs), written into it by each video frame's command buffer.
    tone: Option<(vk::Buffer, vk::DeviceMemory)>,
    /// Motion blur: command buffers for the frames that are only blended, used
    /// in turn. The flag says whether the fence has a submission to wait for.
    ring: Vec<(vk::CommandBuffer, vk::Fence, bool)>,
    /// Game frames seen since the start.
    presented: u64,
    /// Frame skipping is on: a blur cycle is K blended frames and one long one.
    skip: bool,
    /// Each blended frame's weight in its video frame (`shutter.rs`).
    weights: Vec<f32>,
    slots: Arc<Vec<Slot>>,
    free: Receiver<usize>,
    jobs: Option<Sender<usize>>,
    writer: Option<JoinHandle<Result<WriterStats, String>>>,
    /// ffmpeg; None for the viewfinder, whose frames go back into the window.
    encoder: Option<Child>,
    /// Slot recorded for the present in progress, sent to the writer afterwards.
    pending: Option<usize>,
    /// Video frames submitted so far.
    pub submitted: u64,
    started: Instant,
    waited_for_slot: Duration,
    /// Time spent waiting for a blend-only frame's command buffer to come free,
    /// and recording and submitting (all frames).
    waited_for_ring: Duration,
    recording: Duration,
    submitting: Duration,
    /// The card's time per step of each video frame, for the log.
    times: crate::stage_time::StageTimes,
    /// Tests of the viewfinder (SRL_CAPTURE_VIEWFINDER_SNAP): each slot's picture copied where it can be read.
    snaps: Option<Arc<Vec<Slot>>>,
    /// Path trails and name tags drawn into each blended frame (trails.rs).
    trails: Option<crate::trails::Trails>,
}

impl Capture {
    pub unsafe fn start(
        dd: &DeviceData,
        family: u32,
        extent: vk::Extent2D,
        format: vk::Format,
    ) -> Result<Self, String> {
        if !extent.width.is_multiple_of(4) || !extent.height.is_multiple_of(2) {
            return Err(format!("{}x{} isn't a multiple of 4x2", extent.width, extent.height));
        }
        let d = &dd.d;
        let err = |e: vk::Result| e.to_string();

        let cfg = &*CONFIG;
        let pipes = Pipelines::create(d)?;
        let pool = d
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(err)?;
        let blur = cfg.blur_mult > 1;
        let skip = blur && cfg.blur_skip && cfg.blur_frames < cfg.blur_mult && crate::clock_link::clock_skipping();
        // One per slot, then the ring for motion blur's blend-only frames.
        let mut cmds = gpu_resources::command_buffers(dd, pool, SLOTS + if blur { RING } else { 0 })?;
        let mut ring = Vec::new();
        for cmd in cmds.split_off(SLOTS) {
            ring.push((cmd, d.create_fence(&vk::FenceCreateInfo::default(), None).map_err(err)?, false));
        }
        // NV12: 1.5 bytes a pixel; P010 (10-bit): 3; the viewfinder's picture: 4.
        let size = extent.width as u64
            * extent.height as u64
            * if cfg.viewfinder {
                8
            } else if cfg.deep {
                6
            } else {
                3
            }
            / 2;
        // The viewfinder's picture stays on the card: written into the computer's
        // memory it took 10 ms a frame (2026-11-26), the copy back being under 1.
        // Tests that save a picture get it copied out into readable slots of their own.
        let snaps = if cfg.viewfinder && crate::present::viewfinder_snaps() {
            Some(Arc::new(gpu_resources::slots(dd, cmds.clone(), size, false)?.0))
        } else {
            None
        };
        let (slots, mem_flags) = gpu_resources::slots(dd, cmds, size, cfg.viewfinder)?;
        let slots = Arc::new(slots);
        let pixels = extent.width as u64 * extent.height as u64;
        let fx = &crate::depth::look::LOOK;
        let per_video_frame = fx.per_video_frame();
        let blend = if blur || per_video_frame {
            Some(gpu_resources::gpu_buffer(dd, pixels * 16, vk::BufferUsageFlags::empty())?)
        } else {
            None
        };
        // Half-resolution pictures: depth of field's two, the light shafts' two,
        // bounced light's three (after those).
        let half = extent.width.div_ceil(2) as u64 * extent.height.div_ceil(2) as u64;
        let parts = if fx.bounce.is_some() {
            7
        } else if fx.shafts.is_some() {
            4
        } else {
            2
        };
        let tone = if crate::depth::look::tone_room() {
            let size = crate::tone::FLOATS as u64 * 4;
            Some(gpu_resources::gpu_buffer(dd, size, vk::BufferUsageFlags::TRANSFER_DST)?)
        } else {
            None
        };
        let dof = if per_video_frame {
            Some(gpu_resources::gpu_buffer(dd, half * 16 * parts, vk::BufferUsageFlags::empty())?)
        } else {
            None
        };

        let (jobs_tx, jobs_rx) = channel();
        let (free_tx, free_rx) = channel();
        for i in 0..SLOTS {
            free_tx.send(i).unwrap();
        }
        let coherent = mem_flags.contains(vk::MemoryPropertyFlags::HOST_COHERENT);
        let (dev, slots2) = (d.clone(), slots.clone());
        let readable = snaps.clone();
        // Encoder process and the writer thread feeding it; the viewfinder's
        // thread only hands each slot back once the GPU is done with it.
        let (encoder, writer) = if cfg.viewfinder {
            let writer = std::thread::Builder::new()
                .name("srl-viewfinder".into())
                .spawn(move || encoder::recycler(dev, slots2, readable, size as usize, jobs_rx, free_tx))
                .map_err(|e| e.to_string())?;
            (None, writer)
        } else {
            let mut encoder = encoder::spawn(cfg, cfg.out.as_ref().unwrap(), extent)?;
            let stdin = encoder.stdin.take().unwrap();
            let writer = std::thread::Builder::new()
                .name("srl-capture-writer".into())
                .spawn(move || encoder::writer(dev, slots2, size as usize, coherent, jobs_rx, free_tx, stdin))
                .map_err(|e| e.to_string())?;
            (Some(encoder), writer)
        };

        if cfg.viewfinder {
            log!("viewfinder {}x{}: the look effects in the window", extent.width, extent.height);
        } else {
            log!(
                "recording {}x{} at {} fps as {}, {SLOTS} frames in flight, readback memory {mem_flags:?}; ffmpeg {}",
                extent.width,
                extent.height,
                cfg.fps,
                if cfg.deep { "P010 (10-bit)" } else { "NV12" },
                cfg.args.join(" ")
            );
            if let Some(t) = &fx.tone {
                log!("{}", t.describe());
            }
        }
        if blur {
            log!(
                "motion blur: {} game frames per video frame, the first {} blended (exposure {:.2})",
                cfg.blur_mult,
                cfg.blur_frames,
                cfg.blur_frames as f64 / cfg.blur_mult as f64
            );
            if cfg.shutter_fade > 0.0 {
                log!("shutter fade {:.2}: the blended frames weigh less toward both ends", cfg.shutter_fade);
            }
            if skip {
                log!(
                    "frame skipping: the other {} game frames are covered by one long frame",
                    cfg.blur_mult - cfg.blur_frames
                );
            } else if cfg.blur_skip && cfg.blur_frames < cfg.blur_mult {
                log!("no frame skipping: needs the game-time clock and the srl_tickrate plugin's host_framerate hook");
            }
        }
        Ok(Capture {
            extent,
            srgb: matches!(format, vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB),
            pool,
            pipes,
            blend,
            dof,
            tone,
            ring,
            presented: 0,
            skip,
            weights: crate::shutter::weights(cfg.blur_frames as usize, cfg.shutter_fade),
            slots,
            free: free_rx,
            jobs: Some(jobs_tx),
            writer: Some(writer),
            encoder,
            pending: None,
            submitted: 0,
            started: Instant::now(),
            waited_for_slot: Duration::ZERO,
            waited_for_ring: Duration::ZERO,
            recording: Duration::ZERO,
            submitting: Duration::ZERO,
            times: crate::stage_time::StageTimes::create(dd)?,
            snaps,
            trails: crate::trails::Trails::start(dd, extent),
        })
    }

    /// Presents per video frame.
    fn cycle(&self) -> u64 {
        let cfg = &*CONFIG;
        if self.skip { cfg.blur_frames + 1 } else { cfg.blur_mult }
    }

    /// Records and submits this game frame's work on swapchain image `index`,
    /// waiting on the app's present semaphores and signalling `signal`. False
    /// if the frame needs nothing (motion blur, outside the exposure): then
    /// nothing was submitted and the present must go ahead as it came.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn submit(
        &mut self,
        dd: &DeviceData,
        queue: vk::Queue,
        sc: &mut Swapchain,
        index: usize,
        waits: &[vk::Semaphore],
        signal: vk::Semaphore,
        look: Option<vk::Buffer>,
        look_ready: bool,
        view: &crate::depth::look::View,
    ) -> Result<bool, String> {
        let cfg = &*CONFIG;
        let blur = self.blend.is_some();
        let phase = self.presented % self.cycle();
        self.presented += 1;
        if blur && phase >= cfg.blur_frames {
            return Ok(false);
        }
        // Whether this game frame completes a video frame.
        let output = !blur || phase == cfg.blur_frames - 1;
        let d = &dd.d;
        let err = |e: vk::Result| e.to_string();

        // A slot for a video frame; otherwise the next command buffer of the ring.
        let (slot_index, cmd, fence) = if output {
            let t = Instant::now();
            let Ok(i) = self.free.recv() else { return Err(self.writer_error()) };
            self.waited_for_slot += t.elapsed();
            (i, self.slots[i].cmd, self.slots[i].fence)
        } else {
            let i = (self.presented % RING as u64) as usize;
            let (cmd, fence, used) = self.ring[i];
            if used {
                let t = Instant::now();
                d.wait_for_fences(&[fence], true, u64::MAX).map_err(err)?;
                d.reset_fences(&[fence]).map_err(err)?;
                self.waited_for_ring += t.elapsed();
            }
            self.ring[i].2 = true;
            (0, cmd, fence)
        };
        let slot = self.slots[slot_index];

        let trail_view = self.trails.as_ref().map(|t| t.view);
        let set = self.pipes.frame_set(
            d,
            sc,
            index,
            slot_index,
            &slot,
            self.blend,
            look,
            self.dof.map(|(b, _)| b),
            trail_view,
            self.tone.map(|(b, _)| b),
        )?;

        let image = sc.images[index];
        let range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let barrier = |old, new, src, dst| {
            vk::ImageMemoryBarrier::default()
                .old_layout(old)
                .new_layout(new)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(range)
        };
        let buffer_barrier = |buf, src, dst| {
            vk::BufferMemoryBarrier::default()
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(buf)
                .size(vk::WHOLE_SIZE)
        };
        let shader_rw = vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE;
        let t_record = Instant::now();
        d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()).map_err(err)?;
        d.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )
        .map_err(err)?;
        if output {
            self.times.begin(d, cmd, slot_index);
        }
        // This game frame's trails, at its moment of the video: video frames
        // so far plus the shutter's steps into this one; the viewfinder's from the clock.
        let frame = ((self.presented - 1) / self.cycle()) as f64;
        let trails = match self.trails.as_mut() {
            Some(t) if cfg.viewfinder => match t.live(dd) {
                Some(game) => t.record(d, cmd, game, view)?,
                None => false,
            },
            Some(t) => {
                let n = cfg.blur_mult.max(1) as f64;
                let fps: f64 = cfg.fps.parse().unwrap_or(60.0);
                let game = t.game_at((frame * n + phase as f64) / (fps * n));
                t.record(d, cmd, game, view)?
            }
            None => false,
        };
        let mark = |n| {
            if output {
                self.times.mark(d, cmd, slot_index, n)
            }
        };
        // The blend buffer was last written by the previous frame's submission.
        let blend_barriers: Vec<_> =
            self.blend.iter().map(|&(buf, _)| buffer_barrier(buf, shader_rw, shader_rw)).collect();
        // The depth's effects were written by its own submission just before.
        let look_written = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)];
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            if look_ready { &look_written } else { &[] },
            &blend_barriers,
            &[barrier(
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::MEMORY_WRITE,
                vk::AccessFlags::SHADER_READ,
            )],
        );
        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes.layout, 0, &[set], &[]);
        let (w, h) = (self.extent.width, self.extent.height);
        let mut params = [0u8; PARAMS_SIZE as usize];
        params[0..4].copy_from_slice(&w.to_ne_bytes());
        params[4..8].copy_from_slice(&h.to_ne_bytes());
        params[8..12].copy_from_slice(&(self.srgb as u32).to_ne_bytes());
        params[12..16].copy_from_slice(&((phase == 0) as u32).to_ne_bytes());
        params[16..20].copy_from_slice(&self.weights[(phase as usize).min(self.weights.len() - 1)].to_ne_bytes());
        // What's on now (the live viewfinder's can change); the buffers' layout is LOOK's.
        let fx = &*crate::depth::look::now();
        let room = &crate::depth::look::LOOK;
        let look_bits = if !look_ready {
            0u32
        } else {
            let ao = match &fx.ao {
                Some(a) if a.show => 2,
                Some(_) => 1,
                None => 0,
            };
            ao | if fx.haze.is_some() { 4 } else { 0 }
                | if fx.dof.is_some() && output { 8 } else { 0 }
                | if fx.shafts.is_some() && output { 16 } else { 0 }
                | match &fx.bounce {
                    Some(b) if output => 32 | if b.show { 64 } else { 0 },
                    _ => 0,
                }
                | if fx.gap { 128 } else { 0 }
                | if fx.weather.as_ref().is_some_and(|w| w.show_open) { 512 } else { 0 }
                | if fx.weather.as_ref().is_some_and(|w| w.snow > 0.0 || w.snow_from.is_some_and(|a| a > 0.0)) {
                    1024
                } else {
                    0
                }
                | if room.plain_room() && fx.weather.as_ref().is_some_and(|w| w.overcast > 0.0) { 2048 } else { 0 }
                | if room.weather.is_some() && fx.weather.as_ref().is_some_and(|w| w.lights > 0.0) { 16384 } else { 0 }
                | match fx.weather.as_ref().and_then(|w| w.falling.as_ref()) {
                    Some(f) if room.weather.is_some() => {
                        if f.rain {
                            8192
                        } else {
                            4096
                        }
                    }
                    _ => 0,
                }
        };
        // The colour needs no depth: on whenever set (nv12.wgsl `grade`).
        let tone = fx.tone.as_ref().zip(self.tone).filter(|_| output);
        let look_bits = look_bits | if tone.is_some() { 256 } else { 0 };
        params[20..24].copy_from_slice(&look_bits.to_ne_bytes());
        params[24..28].copy_from_slice(&crate::depth::look::dof_radius(fx, h).to_ne_bytes());
        // The output: 0 NV12, 1 P010, the viewfinder's picture 2 (BGRA bytes) or 3 (RGBA).
        let bgra = matches!(sc.format, vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB);
        let out_kind: u32 = if cfg.viewfinder { if bgra { 2 } else { 3 } } else { cfg.deep as u32 };
        params[48..52].copy_from_slice(&out_kind.to_ne_bytes());
        params[92..96].copy_from_slice(&(trails as u32).to_ne_bytes());
        if let Some(s) = &fx.shafts {
            let words = [s.strength, s.length, s.colour[0], s.colour[1], s.colour[2]];
            for (i, v) in words.iter().enumerate() {
                params[28 + i * 4..32 + i * 4].copy_from_slice(&v.to_ne_bytes());
            }
        }
        if let Some(b) = &fx.bounce {
            for (i, v) in [b.light, b.radius].iter().enumerate() {
                params[52 + i * 4..56 + i * 4].copy_from_slice(&v.to_ne_bytes());
            }
        }
        if fx.gap {
            // Past the gap fill's camera (4 vec4s), where each point's motion starts.
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            params[60..64].copy_from_slice(&((room.gap_base(points) + 4) as u32).to_ne_bytes());
        }
        if room.dof.is_some() || room.weather.is_some() {
            // Each point's 2x2 pixel distances, to keep in-focus pixels and the weather's edges sharp.
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            params[64..68].copy_from_slice(&(room.pixels_base(points) as u32).to_ne_bytes());
        }
        if room.weather.is_some() {
            // Each point's weather (depth.wgsl `look_at`): how open the sky is above it, its snow.
            let points = w.div_ceil(2) as u64 * h.div_ceil(2) as u64;
            params[96..100].copy_from_slice(&(room.weather_base(points) as u32).to_ne_bytes());
            params[100..104].copy_from_slice(&(room.falling_base(points) as u32).to_ne_bytes());
            params[104..108].copy_from_slice(&(room.decor_at(points) as u32).to_ne_bytes());
        }
        // The viewfinder's note stays sharp and readable (nv12.wgsl `in_note`).
        if cfg.viewfinder {
            for (i, word) in crate::clock_link::note_boxes(w, h).iter().enumerate() {
                params[68 + i * 4..72 + i * 4].copy_from_slice(&word.to_ne_bytes());
            }
        }
        d.cmd_push_constants(cmd, self.pipes.layout, vk::ShaderStageFlags::COMPUTE, 0, &params);
        if let Some((buf, _)) = self.blend {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes.accumulate);
            d.cmd_dispatch(cmd, w.div_ceil(8), h.div_ceil(8), 1);
            mark(1);
            if output {
                let after = |bufs: &[vk::Buffer]| {
                    let b: Vec<_> = bufs
                        .iter()
                        .map(|&b| buffer_barrier(b, vk::AccessFlags::SHADER_WRITE, vk::AccessFlags::SHADER_READ))
                        .collect();
                    let c = vk::PipelineStageFlags::COMPUTE_SHADER;
                    d.cmd_pipeline_barrier(cmd, c, c, vk::DependencyFlags::empty(), &[], &b, &[]);
                };
                after(&[buf]);
                // Depth of field, once per video frame, on the blended frame.
                if let Some((dof, _)) = self.dof.filter(|_| look_bits & 8 != 0) {
                    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
                    d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes.dof_down);
                    d.cmd_dispatch(cmd, hw.div_ceil(8), hh.div_ceil(8), 1);
                    after(&[dof]);
                    d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes.dof_gather);
                    d.cmd_dispatch(cmd, hw.div_ceil(8), hh.div_ceil(8), 1);
                    after(&[dof]);
                }
                // Light shafts, once per video frame: what shines, then the two blurs.
                if let Some((buf, _)) = self.dof.filter(|_| look_bits & 16 != 0) {
                    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
                    for p in self.pipes.shafts {
                        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, p);
                        d.cmd_dispatch(cmd, hw.div_ceil(8), hh.div_ceil(8), 1);
                        after(&[buf]);
                    }
                }
                // Bounced light, once per video frame: the frame at half
                // resolution, the gathering, the smoothing.
                if let Some((buf, _)) = self.dof.filter(|_| look_bits & 32 != 0) {
                    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
                    for p in self.pipes.bounce {
                        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, p);
                        d.cmd_dispatch(cmd, hw.div_ceil(8), hh.div_ceil(8), 1);
                        after(&[buf]);
                    }
                }
            }
        }
        if self.blend.is_none() {
            mark(1);
        }
        mark(2);
        if let Some((t, (buf, _))) = tone {
            // Written in order with the frames: the last one's reads first, this one's after.
            let c = vk::PipelineStageFlags::COMPUTE_SHADER;
            let t_stage = vk::PipelineStageFlags::TRANSFER;
            d.cmd_pipeline_barrier(cmd, c, t_stage, vk::DependencyFlags::empty(), &[], &[], &[]);
            d.cmd_update_buffer(cmd, buf, 0, &t.bytes());
            let written = buffer_barrier(buf, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ);
            d.cmd_pipeline_barrier(cmd, t_stage, c, vk::DependencyFlags::empty(), &[], &[written], &[]);
        }
        if output {
            d.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                if blur { self.pipes.resolve } else { self.pipes.direct },
            );
            // A block of 4x2 pixels per invocation (P010: 2x2).
            d.cmd_dispatch(
                cmd,
                (w / if cfg.deep && !cfg.viewfinder { 2 } else { 4 }).div_ceil(8),
                (h / 2).div_ceil(8),
                1,
            );
        }
        mark(3);
        if cfg.viewfinder && output {
            // The picture with its effects back into the window's image.
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[buffer_barrier(slot.buf, vk::AccessFlags::SHADER_WRITE, vk::AccessFlags::TRANSFER_READ)],
                &[barrier(
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::AccessFlags::SHADER_READ,
                    vk::AccessFlags::TRANSFER_WRITE,
                )],
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1),
                )
                .image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
            d.cmd_copy_buffer_to_image(cmd, slot.buf, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region]);
            if let Some(snaps) = &self.snaps {
                let size = w as u64 * h as u64 * 4;
                d.cmd_copy_buffer(cmd, slot.buf, snaps[slot_index].buf, &[vk::BufferCopy::default().size(size)]);
                d.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::HOST,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[buffer_barrier(
                        snaps[slot_index].buf,
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::HOST_READ,
                    )],
                    &[],
                );
            }
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::empty(),
                )],
            );
        } else {
            let to_host = [buffer_barrier(slot.buf, vk::AccessFlags::SHADER_WRITE, vk::AccessFlags::HOST_READ)];
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::HOST | vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                if output { &to_host } else { &[] },
                &[barrier(
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    vk::AccessFlags::SHADER_READ,
                    vk::AccessFlags::empty(),
                )],
            );
        }
        mark(4);
        d.end_command_buffer(cmd).map_err(err)?;

        let stages = vec![vk::PipelineStageFlags::ALL_COMMANDS; waits.len()];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(waits)
            .wait_dst_stage_mask(&stages)
            .command_buffers(std::slice::from_ref(&cmd))
            .signal_semaphores(std::slice::from_ref(&signal));
        let t_submit = Instant::now();
        self.recording += t_submit - t_record;
        d.queue_submit(queue, &[submit], fence).map_err(err)?;
        self.submitting += t_submit.elapsed();
        if output {
            self.pending = Some(slot_index);
            self.submitted += 1;
        }
        Ok(true)
    }

    /// Whether the next game frame goes into the video (motion blur leaves out
    /// those outside the exposure).
    pub fn next_is_used(&self) -> bool {
        self.blend.is_none() || self.presented % self.cycle() < CONFIG.blur_frames
    }

    /// Whether the next game frame is frame skipping's long one (never blended
    /// in; srl_tickrate may draw it plain, `SRL_PLAIN_FRAME`).
    pub fn next_is_long(&self) -> bool {
        self.skip && self.presented % self.cycle() == CONFIG.blur_frames
    }

    /// The next game frame's place in its video frame's cycle (0 the first
    /// blended; at `blur_frames` and on, not blended).
    pub fn next_phase(&self) -> u64 {
        if self.blend.is_none() { 0 } else { self.presented % self.cycle() }
    }

    /// Whether the next game frame is the last one blended into its video frame.
    pub fn next_is_last_used(&self) -> bool {
        self.blend.is_none() || self.presented % self.cycle() == CONFIG.blur_frames - 1
    }

    /// Whether the frame submitted last finished a video frame.
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Hands the frame submitted last to the writer thread.
    pub fn send_pending(&mut self) -> Result<(), String> {
        if let Some(i) = self.pending.take()
            && self.jobs.as_ref().unwrap().send(i).is_err()
        {
            return Err(self.writer_error());
        }
        Ok(())
    }

    fn writer_error(&mut self) -> String {
        match self.writer.take().map(|w| w.join()) {
            Some(Ok(Err(e))) => e,
            _ => "writer thread stopped".into(),
        }
    }

    /// Frees descriptor sets made for a swapchain that is going away.
    pub unsafe fn forget_swapchain(&self, dd: &DeviceData, sc: &mut Swapchain) {
        self.pipes.forget_swapchain(&dd.d, sc);
    }

    /// Lets the writer finish the queued frames, closes ffmpeg's input so it
    /// finalises the file, and frees everything. The device must be idle.
    pub unsafe fn finish(mut self, dd: &DeviceData) {
        let _ = self.send_pending();
        drop(self.jobs.take());
        let stats = self.writer.take().map(|w| w.join());
        let status = self.encoder.as_mut().map(|e| e.wait());
        let secs = self.started.elapsed().as_secs_f64();
        log!(
            "layer work over {} game frames: {:.2}s waiting for blend command buffers, {:.2}s recording commands, {:.2}s submitting",
            self.presented,
            self.waited_for_ring.as_secs_f64(),
            self.recording.as_secs_f64(),
            self.submitting.as_secs_f64()
        );
        if let Some(line) = self.times.describe() {
            log!("{line}");
        }
        match stats {
            Some(Ok(Ok(s))) => log!(
                "done: {} frames in {secs:.2}s ({:.1} fps). Game thread waited {:.2}s for a free slot; writer waited {:.2}s on the GPU, {:.2}s on ffmpeg. ffmpeg {status:?}",
                s.frames,
                s.frames as f64 / secs,
                self.waited_for_slot.as_secs_f64(),
                s.gpu_wait.as_secs_f64(),
                s.pipe_wait.as_secs_f64(),
            ),
            Some(Ok(Err(e))) => log!("stopped with error: {e}; ffmpeg {status:?}"),
            _ => log!("writer thread gone; ffmpeg {status:?}"),
        }
        let d = &dd.d;
        for s in self.slots.iter().chain(self.snaps.iter().flat_map(|v| v.iter())) {
            if s.ptr != 0 {
                d.unmap_memory(s.mem);
            }
            d.destroy_buffer(s.buf, None);
            d.free_memory(s.mem, None);
            d.destroy_fence(s.fence, None);
        }
        for (_, fence, _) in &self.ring {
            d.destroy_fence(*fence, None);
        }
        for (buf, mem) in self.blend.into_iter().chain(self.dof).chain(self.tone) {
            d.destroy_buffer(buf, None);
            d.free_memory(mem, None);
        }
        self.times.destroy(d);
        if let Some(t) = self.trails.take() {
            log!("trails drawn into {} game frames", t.drawn);
            t.destroy(d);
        }
        d.destroy_command_pool(self.pool, None);
        self.pipes.destroy(d);
    }
}
