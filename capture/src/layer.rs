// The Vulkan layer plumbing: the loader's structures, dispatch (which calls we hook), instance and device creation, and the per-instance and per-device tables.

use crate::DeviceData;
use crate::DeviceState;
use crate::SetDeviceLoaderData;
use crate::config::CONFIG;
use crate::depth::track::TRACKING;
use crate::depth::track::cmd_clear_attachments;
use crate::depth::track::cmd_draw;
use crate::depth::track::cmd_draw_indexed;
use crate::depth::track::cmd_end_rendering;
use crate::depth::track::cmd_end_rendering_khr;
use crate::image_log::LOG_IMAGES;
use crate::image_log::cmd_begin_rendering;
use crate::image_log::cmd_begin_rendering_khr;
use crate::image_log::cmd_resolve_image;
use crate::image_log::create_image;
use crate::image_log::create_image_view;
use crate::jitter::JITTER;
use crate::jitter::cmd_set_viewport;
use crate::jitter::cmd_set_viewport_with_count;
use crate::present::create_swapchain;
use crate::present::destroy_swapchain;
use crate::present::queue_present;
use crate::present::release_swapchain;
use ash::vk::{self, Handle};
use std::{
    collections::HashMap,
    ffi::{CStr, c_char, c_void},
    mem::transmute,
    ptr::null_mut,
    sync::{Arc, LazyLock, Mutex},
};
pub(crate) const LOADER_INSTANCE_CREATE_INFO: vk::StructureType = vk::StructureType::from_raw(47);

pub(crate) const LOADER_DEVICE_CREATE_INFO: vk::StructureType = vk::StructureType::from_raw(48);

pub(crate) const LAYER_LINK_INFO: i32 = 0;

pub(crate) const LOADER_DATA_CALLBACK: i32 = 1;

#[repr(C)]
pub(crate) struct LayerInstanceLink {
    pub(crate) next: *mut LayerInstanceLink,
    pub(crate) next_gipa: vk::PFN_vkGetInstanceProcAddr,
    pub(crate) next_gpdpa: *const c_void,
}

#[repr(C)]
pub(crate) struct LayerDeviceLink {
    pub(crate) next: *mut LayerDeviceLink,
    pub(crate) next_gipa: vk::PFN_vkGetInstanceProcAddr,
    pub(crate) next_gdpa: vk::PFN_vkGetDeviceProcAddr,
}

/// VkLayerInstanceCreateInfo / VkLayerDeviceCreateInfo. The union is only
/// ever read through its first pointer.
#[repr(C)]
pub(crate) struct LayerCreateInfo {
    pub(crate) s_type: vk::StructureType,
    pub(crate) p_next: *const c_void,
    pub(crate) function: i32,
    pub(crate) u: *mut c_void,
}

#[repr(C)]
pub struct NegotiateLayerInterface {
    pub(crate) s_type: i32,
    pub(crate) p_next: *mut c_void,
    pub(crate) loader_layer_interface_version: u32,
    pub(crate) pfn_get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    pub(crate) pfn_get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    pub(crate) pfn_get_physical_device_proc_addr: *const c_void,
}

pub(crate) unsafe fn find_layer_info(
    mut p: *const c_void,
    s_type: vk::StructureType,
    function: i32,
) -> *mut LayerCreateInfo {
    while !p.is_null() {
        let info = p as *mut LayerCreateInfo;
        if (*info).s_type == s_type && (*info).function == function {
            return info;
        }
        p = (*info).p_next;
    }
    null_mut()
}

/// Dispatchable handles start with the loader's dispatch table pointer, which
/// is shared by an instance and its physical devices, and by a device and its
/// queues and command buffers.
pub(crate) unsafe fn key<H: Handle>(h: H) -> usize {
    *(h.as_raw() as *const usize)
}

pub(crate) struct InstanceData {
    pub(crate) handle: vk::Instance,
    pub(crate) next_gipa: vk::PFN_vkGetInstanceProcAddr,
    pub(crate) fns: ash::Instance,
}

pub(crate) static INSTANCES: LazyLock<Mutex<HashMap<usize, Arc<InstanceData>>>> = LazyLock::new(Default::default);

pub(crate) static DEVICES: LazyLock<Mutex<HashMap<usize, Arc<DeviceData>>>> = LazyLock::new(Default::default);

pub(crate) fn instance_for(k: usize) -> Option<Arc<InstanceData>> {
    let map = INSTANCES.lock().unwrap();
    map.get(&k).cloned().or_else(|| if map.len() == 1 { map.values().next().cloned() } else { None })
}

pub(crate) fn device_for(k: usize) -> Option<Arc<DeviceData>> {
    DEVICES.lock().unwrap().get(&k).cloned()
}

pub(crate) unsafe fn device_hook(name: &CStr) -> vk::PFN_vkVoidFunction {
    match name.to_bytes() {
        b"vkGetDeviceProcAddr" => pfn!(get_device_proc_addr, vk::PFN_vkGetDeviceProcAddr),
        b"vkDestroyDevice" => pfn!(destroy_device, vk::PFN_vkDestroyDevice),
        b"vkGetDeviceQueue" => pfn!(get_device_queue, vk::PFN_vkGetDeviceQueue),
        b"vkGetDeviceQueue2" => pfn!(get_device_queue2, vk::PFN_vkGetDeviceQueue2),
        b"vkCreateSwapchainKHR" => pfn!(create_swapchain, vk::PFN_vkCreateSwapchainKHR),
        b"vkDestroySwapchainKHR" => pfn!(destroy_swapchain, vk::PFN_vkDestroySwapchainKHR),
        b"vkQueuePresentKHR" => pfn!(queue_present, vk::PFN_vkQueuePresentKHR),
        b"vkCreateImage" if *LOG_IMAGES || CONFIG.active() => pfn!(create_image, vk::PFN_vkCreateImage),
        b"vkCreateImageView" if *LOG_IMAGES || *TRACKING => pfn!(create_image_view, vk::PFN_vkCreateImageView),
        b"vkCmdBeginRendering" if *LOG_IMAGES || *TRACKING || JITTER.is_some() => {
            pfn!(cmd_begin_rendering, vk::PFN_vkCmdBeginRendering)
        }
        b"vkCmdBeginRenderingKHR" if *LOG_IMAGES || *TRACKING || JITTER.is_some() => {
            pfn!(cmd_begin_rendering_khr, vk::PFN_vkCmdBeginRendering)
        }
        b"vkCmdEndRendering" if *TRACKING || JITTER.is_some() => pfn!(cmd_end_rendering, vk::PFN_vkCmdEndRendering),
        b"vkCmdEndRenderingKHR" if *TRACKING || JITTER.is_some() => {
            pfn!(cmd_end_rendering_khr, vk::PFN_vkCmdEndRendering)
        }
        b"vkCmdClearAttachments" if *TRACKING => pfn!(cmd_clear_attachments, vk::PFN_vkCmdClearAttachments),
        b"vkCmdDraw" if *TRACKING || JITTER.is_some() => pfn!(cmd_draw, vk::PFN_vkCmdDraw),
        b"vkCmdDrawIndexed" if *TRACKING || JITTER.is_some() => pfn!(cmd_draw_indexed, vk::PFN_vkCmdDrawIndexed),
        b"vkCmdSetViewport" if JITTER.is_some() => pfn!(cmd_set_viewport, vk::PFN_vkCmdSetViewport),
        b"vkCmdSetViewportWithCount" | b"vkCmdSetViewportWithCountEXT" if JITTER.is_some() => {
            pfn!(cmd_set_viewport_with_count, vk::PFN_vkCmdSetViewportWithCount)
        }
        b"vkCmdResolveImage" if *LOG_IMAGES => pfn!(cmd_resolve_image, vk::PFN_vkCmdResolveImage),
        _ => None,
    }
}

pub(crate) unsafe fn instance_hook(name: &CStr) -> vk::PFN_vkVoidFunction {
    match name.to_bytes() {
        b"vkGetInstanceProcAddr" => pfn!(get_instance_proc_addr, vk::PFN_vkGetInstanceProcAddr),
        b"vkCreateInstance" => pfn!(create_instance, vk::PFN_vkCreateInstance),
        b"vkDestroyInstance" => pfn!(destroy_instance, vk::PFN_vkDestroyInstance),
        b"vkCreateDevice" => pfn!(create_device, vk::PFN_vkCreateDevice),
        _ => device_hook(name),
    }
}

pub(crate) unsafe extern "system" fn get_instance_proc_addr(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if let Some(f) = instance_hook(CStr::from_ptr(name)) {
        return Some(f);
    }
    if instance == vk::Instance::null() {
        return None;
    }
    let data = instance_for(key(instance))?;
    (data.next_gipa)(instance, name)
}

pub(crate) unsafe extern "system" fn get_device_proc_addr(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if let Some(f) = device_hook(CStr::from_ptr(name)) {
        return Some(f);
    }
    let data = device_for(key(device))?;
    (data.next_gdpa)(device, name)
}

pub(crate) unsafe extern "system" fn create_instance(
    ci: *const vk::InstanceCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::Instance,
) -> vk::Result {
    let info = find_layer_info((*ci).p_next, LOADER_INSTANCE_CREATE_INFO, LAYER_LINK_INFO);
    if info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let link = (*info).u as *mut LayerInstanceLink;
    let next_gipa = (*link).next_gipa;
    (*info).u = (*link).next as *mut c_void;

    let create: vk::PFN_vkCreateInstance = transmute(next_gipa(vk::Instance::null(), c"vkCreateInstance".as_ptr()));
    let r = create(ci, alloc, out);
    if r != vk::Result::SUCCESS {
        return r;
    }
    let handle = *out;
    let fns = ash::Instance::load_with(|n| transmute(next_gipa(handle, n.as_ptr())), handle);
    INSTANCES.lock().unwrap().insert(key(handle), Arc::new(InstanceData { handle, next_gipa, fns }));
    if let Some(out) = &CONFIG.out {
        log!("loaded, will record to {out}");
        #[cfg(windows)]
        crate::win::load_clock();
    } else if cfg!(windows) && std::env::var_os("SRL_CLOCK_LIVE").is_some() && crate::config::started_insecure() {
        // The live viewfinder records nothing but needs the clock (camera, flying); Linux preloads it.
        log!("loaded for the live viewfinder (no recording)");
        #[cfg(windows)]
        crate::win::load_clock();
    }
    vk::Result::SUCCESS
}

pub(crate) unsafe extern "system" fn destroy_instance(instance: vk::Instance, alloc: *const vk::AllocationCallbacks) {
    if let Some(data) = INSTANCES.lock().unwrap().remove(&key(instance)) {
        (data.fns.fp_v1_0().destroy_instance)(instance, alloc);
    }
}

pub(crate) unsafe extern "system" fn create_device(
    pdev: vk::PhysicalDevice,
    ci: *const vk::DeviceCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::Device,
) -> vk::Result {
    let info = find_layer_info((*ci).p_next, LOADER_DEVICE_CREATE_INFO, LAYER_LINK_INFO);
    let Some(inst) = instance_for(key(pdev)) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    if info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let link = (*info).u as *mut LayerDeviceLink;
    let (next_gipa, next_gdpa) = ((*link).next_gipa, (*link).next_gdpa);
    (*info).u = (*link).next as *mut c_void;

    let create: vk::PFN_vkCreateDevice = transmute(next_gipa(inst.handle, c"vkCreateDevice".as_ptr()));
    let r = create(pdev, ci, alloc, out);
    if r != vk::Result::SUCCESS {
        return r;
    }
    let handle = *out;
    let cb = find_layer_info((*ci).p_next, LOADER_DEVICE_CREATE_INFO, LOADER_DATA_CALLBACK);
    let set_loader_data = (!cb.is_null()).then(|| transmute::<*mut c_void, SetDeviceLoaderData>((*cb).u));
    let load = |n: &CStr| transmute(next_gdpa(handle, n.as_ptr()));
    let data = DeviceData {
        handle,
        set_loader_data,
        d: ash::Device::load_with(load, handle),
        swap: ash::khr::swapchain::DeviceFn::load(load),
        next_gdpa,
        mem_props: inst.fns.get_physical_device_memory_properties(pdev),
        timestamp_period: inst.fns.get_physical_device_properties(pdev).limits.timestamp_period,
        state: Mutex::new(DeviceState::default()),
    };
    DEVICES.lock().unwrap().insert(key(handle), Arc::new(data));
    vk::Result::SUCCESS
}

pub(crate) unsafe extern "system" fn destroy_device(device: vk::Device, alloc: *const vk::AllocationCallbacks) {
    let Some(dd) = DEVICES.lock().unwrap().remove(&key(device)) else { return };
    {
        let mut st = dd.state.lock().unwrap();
        let _ = dd.d.device_wait_idle();
        let swapchains: Vec<_> = st.swapchains.drain().map(|(_, sc)| sc).collect();
        for sc in swapchains {
            release_swapchain(&dd, st.capture.as_ref(), sc);
        }
        if let Some(cap) = st.capture.take() {
            cap.finish(&dd);
        }
        if let Some(probe) = st.depth.take() {
            probe.destroy(&dd.d);
        }
    }
    (dd.d.fp_v1_0().destroy_device)(device, alloc);
}

pub(crate) unsafe extern "system" fn get_device_queue(
    device: vk::Device,
    family: u32,
    index: u32,
    out: *mut vk::Queue,
) {
    let Some(dd) = device_for(key(device)) else { return };
    (dd.d.fp_v1_0().get_device_queue)(device, family, index, out);
    dd.state.lock().unwrap().queue_family.insert((*out).as_raw(), family);
}

pub(crate) unsafe extern "system" fn get_device_queue2(
    device: vk::Device,
    info: *const vk::DeviceQueueInfo2,
    out: *mut vk::Queue,
) {
    let Some(dd) = device_for(key(device)) else { return };
    (dd.d.fp_v1_1().get_device_queue2)(device, info, out);
    dd.state.lock().unwrap().queue_family.insert((*out).as_raw(), (*info).queue_family_index);
}
