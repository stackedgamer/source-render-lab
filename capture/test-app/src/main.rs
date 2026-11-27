//! Stand-in for the game: renders a fixed number of frames as fast as it can.
//!
//! Each frame clears the window to a slowly changing colour, draws a square
//! that moves 7 px per frame, and writes the frame number as 16 white/dark
//! blocks along the top, so a captured video can be checked for dropped or
//! repeated frames. Frame content depends only on the frame number, like a
//! game running with a fixed `host_framerate`.
//!
//! Usage: test-app [-insecure] [frames] [width] [height]

#![allow(unsafe_op_in_unsafe_fn)]

use ash::{khr, vk};
use std::time::Instant;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle},
    window::{Window, WindowId},
};

const SQUARE: u32 = 64;
const BIT_BLOCK: u32 = 32;
const BITS: u32 = 16;

struct Gfx {
    _entry: ash::Entry,
    instance: ash::Instance,
    surface_fn: khr::surface::Instance,
    surface: vk::SurfaceKHR,
    device: ash::Device,
    queue: vk::Queue,
    swap_fn: khr::swapchain::Device,
    swapchain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    extent: vk::Extent2D,
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    acquire_sem: vk::Semaphore,
    render_sems: Vec<vk::Semaphore>,
    white_buf: vk::Buffer,
    white_mem: vk::DeviceMemory,
}

struct App {
    frames: u32,
    size: (u32, u32),
    window: Option<Window>,
    gfx: Option<Gfx>,
    frame: u32,
    started: Option<Instant>,
}

fn main() {
    // Flags such as -insecure (which the capture layer requires) are ignored here.
    let args: Vec<u32> =
        std::env::args().skip(1).filter(|a| !a.starts_with('-')).map(|a| a.parse().expect("numbers only")).collect();
    let frames = args.first().copied().unwrap_or(600);
    let size = (args.get(1).copied().unwrap_or(1280), args.get(2).copied().unwrap_or(720));
    let event_loop = EventLoop::new().unwrap();
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App { frames, size, window: None, gfx: None, frame: 0, started: None };
    event_loop.run_app(&mut app).unwrap();
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Source Render Lab test app")
            .with_inner_size(PhysicalSize::new(self.size.0, self.size.1))
            .with_resizable(false);
        let window = el.create_window(attrs).unwrap();
        self.gfx = Some(unsafe { Gfx::new(&window) });
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let WindowEvent::CloseRequested = event {
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        if self.frame == 0 {
            self.started = Some(Instant::now());
        }
        if self.frame >= self.frames {
            let secs = self.started.unwrap().elapsed().as_secs_f64();
            println!(
                "test-app: {} frames at {}x{} in {:.2}s = {:.1} fps",
                self.frames,
                gfx.extent.width,
                gfx.extent.height,
                secs,
                self.frames as f64 / secs
            );
            unsafe { self.gfx.take().unwrap().destroy() };
            el.exit();
            return;
        }
        unsafe { gfx.draw(self.frame) };
        self.frame += 1;
    }
}

impl Gfx {
    unsafe fn new(window: &Window) -> Self {
        let entry = ash::Entry::load().expect("no Vulkan loader");
        let display = window.display_handle().unwrap().as_raw();
        let win = window.window_handle().unwrap().as_raw();

        let exts = ash_window::enumerate_required_extensions(display).unwrap();
        let app_info = vk::ApplicationInfo::default()
            .application_name(c"Source Render Lab test app")
            .api_version(vk::API_VERSION_1_1);
        let instance = entry
            .create_instance(
                &vk::InstanceCreateInfo::default().application_info(&app_info).enabled_extension_names(exts),
                None,
            )
            .unwrap();
        let surface_fn = khr::surface::Instance::new(&entry, &instance);
        let surface = ash_window::create_surface(&entry, &instance, display, win, None).unwrap();

        // First device with a queue that does graphics and can present.
        let (pdev, family) = instance
            .enumerate_physical_devices()
            .unwrap()
            .into_iter()
            .find_map(|pd| {
                instance.get_physical_device_queue_family_properties(pd).iter().enumerate().find_map(|(i, q)| {
                    let present =
                        surface_fn.get_physical_device_surface_support(pd, i as u32, surface).unwrap_or(false);
                    (q.queue_flags.contains(vk::QueueFlags::GRAPHICS) && present).then_some((pd, i as u32))
                })
            })
            .expect("no usable GPU");
        let name = instance.get_physical_device_properties(pdev).device_name_as_c_str().unwrap().to_owned();
        println!("test-app: GPU {}", name.to_string_lossy());

        let prio = [1.0];
        let qci = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&prio)];
        let dev_exts = [khr::swapchain::NAME.as_ptr()];
        let device = instance
            .create_device(
                pdev,
                &vk::DeviceCreateInfo::default().queue_create_infos(&qci).enabled_extension_names(&dev_exts),
                None,
            )
            .unwrap();
        let queue = device.get_device_queue(family, 0);
        let swap_fn = khr::swapchain::Device::new(&instance, &device);

        let caps = surface_fn.get_physical_device_surface_capabilities(pdev, surface).unwrap();
        let formats = surface_fn.get_physical_device_surface_formats(pdev, surface).unwrap();
        let format = formats.iter().find(|f| f.format == vk::Format::B8G8R8A8_UNORM).copied().unwrap_or(formats[0]);
        let modes = surface_fn.get_physical_device_surface_present_modes(pdev, surface).unwrap();
        let mode = [vk::PresentModeKHR::IMMEDIATE, vk::PresentModeKHR::MAILBOX]
            .into_iter()
            .find(|m| modes.contains(m))
            .unwrap_or(vk::PresentModeKHR::FIFO);
        println!("test-app: format {:?}, present mode {:?}", format.format, mode);
        let extent = caps.current_extent;
        let count = if caps.max_image_count == 0 {
            caps.min_image_count + 1
        } else {
            (caps.min_image_count + 1).min(caps.max_image_count)
        };
        let swapchain = swap_fn
            .create_swapchain(
                &vk::SwapchainCreateInfoKHR::default()
                    .surface(surface)
                    .min_image_count(count)
                    .image_format(format.format)
                    .image_color_space(format.color_space)
                    .image_extent(extent)
                    .image_array_layers(1)
                    .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST)
                    .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                    .pre_transform(caps.current_transform)
                    .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                    .present_mode(mode)
                    .clipped(true),
                None,
            )
            .unwrap();
        let images = swap_fn.get_swapchain_images(swapchain).unwrap();

        let pool = device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .unwrap();
        let cmd = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1),
            )
            .unwrap()[0];
        let fence =
            device.create_fence(&vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED), None).unwrap();
        let acquire_sem = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).unwrap();
        let render_sems = images
            .iter()
            .map(|_| device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).unwrap())
            .collect();

        // A small all-white buffer we copy into the image to draw rectangles.
        let bytes = (SQUARE * SQUARE * 4) as u64;
        let white_buf = device
            .create_buffer(&vk::BufferCreateInfo::default().size(bytes).usage(vk::BufferUsageFlags::TRANSFER_SRC), None)
            .unwrap();
        let req = device.get_buffer_memory_requirements(white_buf);
        let mem_props = instance.get_physical_device_memory_properties(pdev);
        let want = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let type_index = (0..mem_props.memory_type_count)
            .find(|&i| {
                req.memory_type_bits & (1 << i) != 0 && mem_props.memory_types[i as usize].property_flags.contains(want)
            })
            .unwrap();
        let white_mem = device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(type_index),
                None,
            )
            .unwrap();
        device.bind_buffer_memory(white_buf, white_mem, 0).unwrap();
        let ptr = device.map_memory(white_mem, 0, bytes, vk::MemoryMapFlags::empty()).unwrap() as *mut u8;
        std::ptr::write_bytes(ptr, 0xFF, bytes as usize);
        device.unmap_memory(white_mem);

        Gfx {
            _entry: entry,
            instance,
            surface_fn,
            surface,
            device,
            queue,
            swap_fn,
            swapchain,
            images,
            extent,
            pool,
            cmd,
            fence,
            acquire_sem,
            render_sems,
            white_buf,
            white_mem,
        }
    }

    unsafe fn draw(&mut self, frame: u32) {
        let d = &self.device;
        d.wait_for_fences(&[self.fence], true, u64::MAX).unwrap();
        d.reset_fences(&[self.fence]).unwrap();
        let (index, _) =
            self.swap_fn.acquire_next_image(self.swapchain, u64::MAX, self.acquire_sem, vk::Fence::null()).unwrap();
        let image = self.images[index as usize];
        let range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);

        d.reset_command_buffer(self.cmd, vk::CommandBufferResetFlags::empty()).unwrap();
        d.begin_command_buffer(
            self.cmd,
            &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )
        .unwrap();
        let to_dst = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        d.cmd_pipeline_barrier(
            self.cmd,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_dst],
        );

        // Background stays dark (at most 0.5) so the white blocks are easy to tell apart.
        let t = frame as f32 / 60.0;
        let color = [0.25 + 0.2 * t.sin(), 0.25 + 0.2 * (t * 1.3).sin(), 0.25 + 0.2 * (t * 0.7).cos(), 1.0];
        d.cmd_clear_color_image(
            self.cmd,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &vk::ClearColorValue { float32: color },
            &[range],
        );

        let rect = |x: u32, y: u32, size: u32| {
            vk::BufferImageCopy::default()
                .buffer_row_length(SQUARE)
                .buffer_image_height(SQUARE)
                .image_subresource(
                    vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1),
                )
                .image_offset(vk::Offset3D { x: x as i32, y: y as i32, z: 0 })
                .image_extent(vk::Extent3D { width: size, height: size, depth: 1 })
        };
        let (w, h) = (self.extent.width, self.extent.height);
        let mut regions = vec![rect((frame * 7) % (w - SQUARE), h / 2 - SQUARE / 2, SQUARE)];
        for bit in 0..BITS {
            if frame & (1 << bit) != 0 {
                regions.push(rect(16 + bit * (BIT_BLOCK + 8), 16, BIT_BLOCK));
            }
        }
        d.cmd_copy_buffer_to_image(self.cmd, self.white_buf, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &regions);

        let to_present = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        d.cmd_pipeline_barrier(
            self.cmd,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_present],
        );
        d.end_command_buffer(self.cmd).unwrap();

        let render_sem = self.render_sems[index as usize];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(std::slice::from_ref(&self.acquire_sem))
            .wait_dst_stage_mask(&[vk::PipelineStageFlags::TRANSFER])
            .command_buffers(std::slice::from_ref(&self.cmd))
            .signal_semaphores(std::slice::from_ref(&render_sem));
        d.queue_submit(self.queue, &[submit], self.fence).unwrap();

        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(std::slice::from_ref(&render_sem))
            .swapchains(std::slice::from_ref(&self.swapchain))
            .image_indices(std::slice::from_ref(&index));
        match self.swap_fn.queue_present(self.queue, &present) {
            Ok(_) | Err(vk::Result::SUBOPTIMAL_KHR) => {}
            Err(e) => panic!("present failed: {e:?}"),
        }
    }

    unsafe fn destroy(self) {
        let d = &self.device;
        d.device_wait_idle().unwrap();
        d.destroy_buffer(self.white_buf, None);
        d.free_memory(self.white_mem, None);
        for s in self.render_sems {
            d.destroy_semaphore(s, None);
        }
        d.destroy_semaphore(self.acquire_sem, None);
        d.destroy_fence(self.fence, None);
        d.destroy_command_pool(self.pool, None);
        self.swap_fn.destroy_swapchain(self.swapchain, None);
        d.destroy_device(None);
        self.surface_fn.destroy_surface(self.surface, None);
        self.instance.destroy_instance(None);
    }
}
