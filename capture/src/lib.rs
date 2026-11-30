//! VK_LAYER_SRL_capture: a Vulkan layer that records every presented frame to a
//! video without writing frames to disk.
//!
//! The loader's entry point and the state shared per device live here. The
//! plumbing (dispatch, instance and device creation) is in `layer.rs`, swapchains
//! and presents in `present.rs`, the recording in `capture.rs`, the settings in
//! `config.rs`, the link to the game-time clock in `clock_link.rs`.
//!
//! Configured through environment variables:
//! - `SRL_CAPTURE_OUT`: output file; without it the layer passes everything through.
//! - `SRL_CAPTURE_FPS`: video frame rate (default 60).
//! - `SRL_CAPTURE_ARGS`: ffmpeg output options (default: NVENC HEVC at CQ 16, BT.709
//!   tags; see docs/capture.md).
//! - `SRL_CAPTURE_FFMPEG`: ffmpeg binary (default `ffmpeg`).
//! - `SRL_CAPTURE_START_FILE`: wait for this file before recording.
//! - `SRL_CAPTURE_FRAMES`: stop after this many video frames.
//! - `SRL_CAPTURE_BLUR_MULT`: motion blur: game frames per video frame (default 1,
//!   no blur). Run the game at `SRL_CAPTURE_FPS` x this, e.g. `host_framerate 900`.
//! - `SRL_CAPTURE_BLUR_EXPOSURE`: the part of each video frame's time the shutter
//!   is open, 0 to 1 (default 0.5). These two are SVR's `motion_blur_fps_mult`
//!   and `motion_blur_exposure`.
//! - `SRL_CAPTURE_SHUTTER_FADE`: the shutter's shape, 0 (equal weights) to 1
//!   (a bell: streaks fade out at their ends); `shutter.rs`.
//! - `SRL_CAPTURE_JITTER`: edges from the blur, each blended frame's scene shifted
//!   within this many pixels (`jitter.rs`; off by default).
//! - `SRL_CAPTURE_LOG_IMAGES=1`: a diagnostic; logs the images the game draws
//!   into and, per 200 presents, which ones its render passes use.
//! - `SRL_CAPTURE_AO`, `SRL_CAPTURE_DOF`, `SRL_CAPTURE_HAZE`: ambient occlusion,
//!   depth of field and distance haze from the game's depth (off by default);
//!   `SRL_CAPTURE_DEPTH_DUMP` / `SRL_CAPTURE_DEPTH_COST` debug that depth (`depth.rs`).
//!
//! Nothing happens unless the process was started with `-insecure`.
//!
//! Prototype limits: captures only the first swapchain of a present, only
//! 8-bit BGRA/RGBA swapchains, and stops if the window size changes.

#![allow(unsafe_op_in_unsafe_fn)]

macro_rules! log {
    ($($t:tt)*) => { eprintln!("[srl-capture] {}", format!($($t)*)) };
}

macro_rules! pfn {
    ($f:expr, $t:ty) => {
        Some(transmute::<$t, unsafe extern "system" fn()>($f))
    };
}

mod capture;
mod clock_link;
mod config;
mod depth;
mod encoder;
mod gpu_resources;
mod image_log;
mod jitter;
mod layer;
mod present;
mod shutter;
mod stage_time;
mod tone;
mod trails;
#[cfg(windows)]
mod win;

use ash::vk::{self};
use capture::Capture;
use layer::{NegotiateLayerInterface, get_device_proc_addr, get_instance_proc_addr};
use std::{collections::HashMap, ffi::c_void, sync::Mutex};

// ---------------------------------------------------------------------------
// Loader interface structs (vk_layer.h); ash doesn't define these.

type SetDeviceLoaderData = unsafe extern "system" fn(vk::Device, *mut c_void) -> vk::Result;

// ---------------------------------------------------------------------------
// Configuration and state.

pub(crate) struct DeviceData {
    pub handle: vk::Device,
    pub set_loader_data: Option<SetDeviceLoaderData>,
    pub d: ash::Device,
    pub mem_props: vk::PhysicalDeviceMemoryProperties,
    /// Nanoseconds per GPU timestamp tick.
    pub timestamp_period: f32,
    swap: ash::khr::swapchain::DeviceFn,
    next_gdpa: vk::PFN_vkGetDeviceProcAddr,
    state: Mutex<DeviceState>,
}

#[derive(Default)]
struct DeviceState {
    queue_family: HashMap<u64, u32>,
    swapchains: HashMap<u64, Swapchain>,
    capture: Option<Capture>,
    /// The game's depth and the effects from it (`depth.rs`), when asked for.
    depth: Option<depth::Depth>,
    /// While recording: presents passed on to the driver and the time they took.
    presents: u64,
    present_time: std::time::Duration,
    /// The whole present hook, our work included.
    hook_time: std::time::Duration,
    /// The same two for the presents that finish a video frame.
    out_presents: u64,
    out_present_time: std::time::Duration,
    out_hook_time: std::time::Duration,
}

pub(crate) struct Swapchain {
    pub images: Vec<vk::Image>,
    pub views: Vec<vk::ImageView>,
    /// Descriptor sets per image and slot, made by the capture on first use.
    pub sets: Vec<[vk::DescriptorSet; capture::SLOTS]>,
    extent: vk::Extent2D,
    format: vk::Format,
    /// Signalled by our conversion, waited on by the real present. One per image.
    sems: Vec<vk::Semaphore>,
    capturable: bool,
}

// ---------------------------------------------------------------------------
// Entry points.

/// The loader's first call into the layer.
///
/// # Safety
/// Called by the Vulkan loader with a valid `NegotiateLayerInterface`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(info: *mut NegotiateLayerInterface) -> vk::Result {
    let info = &mut *info;
    if info.loader_layer_interface_version > 2 {
        info.loader_layer_interface_version = 2;
    }
    info.pfn_get_instance_proc_addr = get_instance_proc_addr;
    info.pfn_get_device_proc_addr = get_device_proc_addr;
    info.pfn_get_physical_device_proc_addr = std::ptr::null();
    vk::Result::SUCCESS
}
