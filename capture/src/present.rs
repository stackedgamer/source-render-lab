// Swapchains and presents: which frames are captured, blended or skipped, and the hand-off to the recording (capture.rs).

use crate::Capture;
use crate::DeviceData;
use crate::DeviceState;
use crate::Swapchain;
use crate::clock_link::ROLES;
use crate::config::CONFIG;
use crate::config::STARTED;
use crate::config::file_exists_any_case;
use crate::image_log::count_present;
use crate::layer::device_for;
use crate::layer::key;
/// Frees what we made for a swapchain. The device must be idle.
use ash::vk::{self, Handle};
use std::{ptr::null_mut, sync::atomic::Ordering};
pub(crate) unsafe fn release_swapchain(dd: &DeviceData, capture: Option<&Capture>, mut sc: Swapchain) {
    if let Some(cap) = capture {
        cap.forget_swapchain(dd, &mut sc);
    }
    for v in sc.views {
        dd.d.destroy_image_view(v, None);
    }
    for s in sc.sems {
        dd.d.destroy_semaphore(s, None);
    }
}

pub(crate) fn supported_format(f: vk::Format) -> bool {
    matches!(
        f,
        vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_UNORM | vk::Format::R8G8B8A8_SRGB
    )
}

pub(crate) unsafe extern "system" fn create_swapchain(
    device: vk::Device,
    ci: *const vk::SwapchainCreateInfoKHR,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::SwapchainKHR,
) -> vk::Result {
    let Some(dd) = device_for(key(device)) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    let create = dd.swap.create_swapchain_khr;
    if !CONFIG.active() {
        return create(device, ci, alloc, out);
    }

    // Our compute shader reads the swapchain images, so they need SAMPLED;
    // the viewfinder copies its picture back in (TRANSFER_DST).
    let mut info = *ci;
    info.image_usage |= vk::ImageUsageFlags::SAMPLED;
    if CONFIG.viewfinder {
        info.image_usage |= vk::ImageUsageFlags::TRANSFER_DST;
    }
    let mut capturable = supported_format(info.image_format);
    let mut r = create(device, &info, alloc, out);
    if r != vk::Result::SUCCESS {
        log!("swapchain with SAMPLED usage failed ({r:?}), not capturing it");
        capturable = false;
        r = create(device, ci, alloc, out);
        if r != vk::Result::SUCCESS {
            return r;
        }
    }

    let mut count = 0;
    let _ = (dd.swap.get_swapchain_images_khr)(device, *out, &mut count, null_mut());
    let mut images = vec![vk::Image::null(); count as usize];
    let _ = (dd.swap.get_swapchain_images_khr)(device, *out, &mut count, images.as_mut_ptr());
    let sems =
        images.iter().map(|_| dd.d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).unwrap()).collect();
    let views = if capturable {
        images
            .iter()
            .map(|&image| {
                let range = vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1);
                dd.d.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(info.image_format)
                        .subresource_range(range),
                    None,
                )
                .unwrap()
            })
            .collect()
    } else {
        Vec::new()
    };
    log!(
        "swapchain {}x{} {:?}, {} images{}",
        info.image_extent.width,
        info.image_extent.height,
        info.image_format,
        count,
        if capturable { "" } else { " (not capturing it)" }
    );
    crate::jitter::set_window(info.image_extent);
    let sc = Swapchain {
        images,
        views,
        sets: Vec::new(),
        extent: info.image_extent,
        format: info.image_format,
        sems,
        capturable,
    };
    dd.state.lock().unwrap().swapchains.insert((*out).as_raw(), sc);
    vk::Result::SUCCESS
}

pub(crate) unsafe extern "system" fn destroy_swapchain(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    alloc: *const vk::AllocationCallbacks,
) {
    let Some(dd) = device_for(key(device)) else { return };
    {
        let mut st = dd.state.lock().unwrap();
        if let Some(sc) = st.swapchains.remove(&swapchain.as_raw()) {
            let _ = dd.d.device_wait_idle();
            release_swapchain(&dd, st.capture.as_ref(), sc);
        }
    }
    (dd.swap.destroy_swapchain_khr)(device, swapchain, alloc);
}

pub(crate) unsafe extern "system" fn queue_present(queue: vk::Queue, pi: *const vk::PresentInfoKHR) -> vk::Result {
    let Some(dd) = device_for(key(queue)) else { return vk::Result::ERROR_DEVICE_LOST };
    let present = dd.swap.queue_present_khr;
    count_present();
    if !CONFIG.active() {
        return present(queue, pi);
    }
    // 1: a recorded frame, 0: not (yet), -1: no srl_clock.so or it can't tell yet.
    let role = ROLES.as_ref().map_or(-1, |r| (r.role)());
    let view = crate::clock_link::present_view();
    if (*pi).swapchain_count == 0 {
        return present(queue, pi);
    }

    let t_hook = std::time::Instant::now();
    let mut st = dd.state.lock().unwrap();
    // Whether the depth's effects were worked out for this frame (depth.rs).
    let every = crate::depth::look::LOOK.every_sample();
    let used = st.capture.as_ref().is_none_or(|c| if every { c.next_is_used() } else { c.next_is_last_used() });
    let plain = st.capture.as_ref().is_some_and(|c| c.next_is_long());
    let phase = st.capture.as_ref().map(|c| c.next_phase());
    let look = *crate::depth::track::TRACKING
        && crate::depth::on_present(
            &dd,
            &mut st,
            queue,
            &*pi,
            used,
            plain,
            view,
            phase,
            CONFIG.viewfinder || role != 0,
        )
        .unwrap_or_else(|e| {
            log!("depth: {e}");
            false
        });
    let sem = match convert(&dd, &mut st, queue, &*pi, role, look, &view) {
        Ok(Some(sem)) => sem,
        Ok(None) => {
            if st.capture.is_none() {
                return present(queue, pi);
            }
            let t = std::time::Instant::now();
            let r = present(queue, pi);
            st.present_time += t.elapsed();
            st.presents += 1;
            st.hook_time += t_hook.elapsed();
            return r;
        }
        Err(e) => {
            stop(&dd, &mut st, &e);
            return present(queue, pi);
        }
    };

    // The present waits on our conversion, which itself waited on the app's semaphores.
    let mut info = *pi;
    info.wait_semaphore_count = 1;
    info.p_wait_semaphores = &sem;
    let t = std::time::Instant::now();
    let r = present(queue, &info);
    st.present_time += t.elapsed();
    st.presents += 1;
    st.hook_time += t_hook.elapsed();
    if st.capture.as_ref().is_some_and(|c| c.has_pending()) {
        st.out_presents += 1;
        st.out_present_time += t.elapsed();
        st.out_hook_time += t_hook.elapsed();
    }
    let cap = st.capture.as_mut().unwrap();
    if let Err(e) = cap.send_pending() {
        stop(&dd, &mut st, &e);
    } else if CONFIG.frames.is_some_and(|n| cap.submitted >= n) {
        let n = cap.submitted;
        stop(&dd, &mut st, &format!("recorded the requested {n} frames"));
    }
    r
}

/// Submits the conversion of the image being presented. Returns the semaphore
/// the present must wait on, or None to present untouched.
pub(crate) unsafe fn convert(
    dd: &DeviceData,
    st: &mut DeviceState,
    queue: vk::Queue,
    pi: &vk::PresentInfoKHR,
    role: i32,
    look_ready: bool,
    view: &crate::depth::look::View,
) -> Result<Option<vk::Semaphore>, String> {
    if st.capture.is_none() && STARTED.load(Ordering::Relaxed) && !CONFIG.viewfinder {
        return Ok(None);
    }
    if CONFIG.viewfinder && VIEWFINDER_OFF.load(Ordering::Relaxed) {
        return Ok(None);
    }
    // No look effect, colour, trail or name tag on: the window shows the game's own picture, with no work and no wait here.
    if CONFIG.viewfinder
        && !*VIEWFINDER_SNAP
        && !crate::depth::look::now().any()
        && crate::depth::look::now().tone.is_none()
        && crate::clock_link::live_moment().1 == 0
    {
        return Ok(None);
    }
    let sc_key = (*pi.p_swapchains).as_raw();
    let index = *pi.p_image_indices as usize;
    let Some(sc) = st.swapchains.get(&sc_key) else { return Ok(None) };
    if !sc.capturable {
        return Ok(None);
    }
    let (extent, format) = (sc.extent, sc.format);
    // The viewfinder's window changed size: start over at the new one.
    if CONFIG.viewfinder && st.capture.as_ref().is_some_and(|c| c.extent != extent) {
        let _ = dd.d.device_wait_idle();
        if let Some(cap) = st.capture.take() {
            for sc in st.swapchains.values_mut() {
                cap.forget_swapchain(dd, sc);
            }
            cap.finish(dd);
        }
    }
    if st.capture.is_none() && CONFIG.viewfinder && !VIEWFINDER_OFF.load(Ordering::Relaxed) {
        STARTED.store(true, Ordering::Relaxed);
        let family = *st.queue_family.get(&queue.as_raw()).ok_or("present queue was never seen")?;
        st.capture = Some(Capture::start(dd, family, extent, format)?);
    }
    if st.capture.is_none() {
        match role {
            0 => return Ok(None),
            1 => log!("srl_clock says this frame starts the recording"),
            _ => {
                if let Some(f) = &CONFIG.start_file {
                    if !file_exists_any_case(f) {
                        return Ok(None);
                    }
                    log!("{} appeared, starting", f.display());
                }
            }
        }
        STARTED.store(true, Ordering::Relaxed);
        let family = *st.queue_family.get(&queue.as_raw()).ok_or("present queue was never seen")?;
        st.capture = Some(Capture::start(dd, family, extent, format)?);
    }
    let cap = st.capture.as_mut().unwrap();
    if cap.extent != extent {
        return Err(format!("window size changed to {}x{}", extent.width, extent.height));
    }
    let sc = st.swapchains.get_mut(&sc_key).unwrap();
    let sem = sc.sems[index];
    let waits = std::slice::from_raw_parts(pi.p_wait_semaphores, pi.wait_semaphore_count as usize);
    // With motion blur, game frames outside the exposure are presented untouched.
    let look = st.depth.as_ref().and_then(|d| d.look_buffer());
    let cap = st.capture.as_mut().unwrap();
    let sc = st.swapchains.get_mut(&sc_key).unwrap();
    Ok(cap.submit(dd, queue, sc, index, waits, sem, look, look_ready, view)?.then_some(sem))
}

/// Tests save the viewfinder's picture (SRL_CAPTURE_VIEWFINDER_SNAP): it always goes through the layer.
static VIEWFINDER_SNAP: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("SRL_CAPTURE_VIEWFINDER_SNAP").is_some());

pub(crate) fn viewfinder_snaps() -> bool {
    *VIEWFINDER_SNAP
}

/// The viewfinder failed once: the window shows the game as it is from then on.
static VIEWFINDER_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) unsafe fn stop(dd: &DeviceData, st: &mut DeviceState, why: &str) {
    log!("stopping capture: {why}");
    if CONFIG.viewfinder {
        VIEWFINDER_OFF.store(true, Ordering::Relaxed);
    }
    if st.presents > 0 {
        log!(
            "window presents while recording: {} in {:.2}s ({:.3} ms each); the whole present hook {:.2}s ({:.3} ms each)",
            st.presents,
            st.present_time.as_secs_f64(),
            st.present_time.as_secs_f64() * 1000.0 / st.presents as f64,
            st.hook_time.as_secs_f64(),
            st.hook_time.as_secs_f64() * 1000.0 / st.presents as f64
        );
        if st.out_presents > 0 {
            log!(
                "of those, the {} that finished a video frame: present {:.3} ms each, the whole hook {:.3} ms each",
                st.out_presents,
                st.out_present_time.as_secs_f64() * 1000.0 / st.out_presents as f64,
                st.out_hook_time.as_secs_f64() * 1000.0 / st.out_presents as f64
            );
        }
    }
    if let Some(cap) = st.capture.take() {
        let _ = dd.d.device_wait_idle();
        for sc in st.swapchains.values_mut() {
            cap.forget_swapchain(dd, sc);
        }
        cap.finish(dd);
    }
}
