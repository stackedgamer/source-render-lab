// The drawer with an OpenGL context of its own and no window, for the export
// (the app's and srl-edit's). Linux: EGL straight on the graphics card's
// device (EGL_EXT_platform_device: NVIDIA's driver and Mesa both have it), no
// display server needed. Windows: WGL needs a window to load its extensions
// and a device context to make a context current (no surfaceless there), so a
// hidden one of its own is made and the context is current on its surface,
// never drawn to. A software renderer is refused: the processor's own path is
// faster than one.
//
// Linux with libglvnd (every distribution's OpenGL): the first vendor library
// to make a context current patches the GL entry points for itself, and
// another one (NVIDIA's EGL beside the app window's GLX) then can't make one
// current at all. So a program with a window of its own calls `prepare` first.

use super::Drawer;
use crate::compose::Plan;
use glow::HasContext;

pub struct Headless {
    drawer: Drawer,
    /// The graphics card's name, as its driver gives it.
    pub renderer: String,
    _context: platform::Context,
}

/// Before any other OpenGL in the process (the app's window): lets the
/// export's context be made current beside it.
pub fn prepare() {
    #[cfg(not(windows))]
    if std::env::var_os("__GLVND_DISALLOW_PATCHING").is_none() {
        // Read once, when libglvnd loads (later than this); costs a jump per GL call.
        std::env::set_var("__GLVND_DISALLOW_PATCHING", "1");
    }
}

impl Headless {
    /// A context and drawer on this thread (used only from it), or why not.
    pub fn new() -> Result<Headless, String> {
        let (context, gl) = platform::open()?;
        // SAFETY: `gl` loads from `context`, current on this thread from here on.
        unsafe {
            let renderer = gl.get_parameter_string(glow::RENDERER);
            let low = renderer.to_lowercase();
            if ["llvmpipe", "softpipe", "software", "gdi generic"].iter().any(|s| low.contains(s)) {
                return Err(format!("only a software renderer ({renderer})"));
            }
            let drawer = Drawer::new(gl)?;
            Ok(Headless { drawer, renderer, _context: context })
        }
    }

    /// `plan` drawn: its RGBA pixels, top row first.
    pub fn draw(&mut self, plan: &Plan) -> Result<Vec<u8>, String> {
        // SAFETY: the context is current on this thread (Headless is neither Send nor Sync).
        unsafe {
            let t = self.drawer.run(plan)?;
            let px = self.drawer.read(&t);
            match self.drawer.gl.get_error() {
                glow::NO_ERROR => Ok(px),
                e => Err(format!("OpenGL error {e:#x}")),
            }
        }
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        // SAFETY: as in `draw`; the context itself goes after this.
        unsafe { self.drawer.delete() }
    }
}

/// glow for the context just made current, once it surely is: libglvnd can
/// refuse without an error (`prepare`), and glow panics then.
///
/// # Safety
/// `get` is the context's own loader, on the thread it was made current on.
unsafe fn load(get: impl Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> Result<glow::Context, String> {
    let get_string = get(c"glGetString");
    if get_string.is_null() {
        return Err("no glGetString".into());
    }
    let get_string: extern "system" fn(u32) -> *const u8 = std::mem::transmute(get_string);
    if get_string(glow::VERSION).is_null() {
        return Err("the context couldn't be made current".into());
    }
    Ok(glow::Context::from_loader_function_cstr(get))
}

/// The OpenGL 3.3 core profile, made current without a surface.
fn attributes(window: Option<raw_window_handle::RawWindowHandle>) -> glutin::context::ContextAttributes {
    use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, Version};
    ContextAttributesBuilder::new()
        .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
        .with_profile(GlProfile::Core)
        .build(window)
}

#[cfg(not(windows))]
mod platform {
    use glutin::api::egl::{context::PossiblyCurrentContext, device::Device, display::Display};
    use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
    use glutin::prelude::*;

    pub(super) struct Context {
        _context: PossiblyCurrentContext,
        _display: Display,
    }

    pub(super) fn open() -> Result<(Context, glow::Context), String> {
        let devices = Device::query_devices().map_err(|e| format!("no EGL devices ({e})"))?;
        let mut why = "no graphics card among the EGL devices".to_string();
        for d in devices.filter(|d| !d.extensions().contains("EGL_MESA_device_software")) {
            // SAFETY: a device EGL itself listed, no display handle.
            match unsafe { on(&d) } {
                Ok(c) => return Ok(c),
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    unsafe fn on(device: &Device) -> Result<(Context, glow::Context), String> {
        let display = Display::with_device(device, None).map_err(|e| e.to_string())?;
        // No surface is ever made: any config will do.
        let template = ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build();
        let config = display.find_configs(template).map_err(|e| e.to_string())?.next().ok_or("no EGL config")?;
        let context = display
            .create_context(&config, &super::attributes(None))
            .and_then(|c| c.make_current_surfaceless())
            .map_err(|e| format!("no OpenGL 3.3 context ({e})"))?;
        let gl = super::load(|s| display.get_proc_address(s))?;
        Ok((Context { _context: context, _display: display }, gl))
    }
}

#[cfg(windows)]
mod platform {
    use glutin::api::wgl::{context::PossiblyCurrentContext, display::Display, surface::Surface};
    use glutin::config::ConfigTemplateBuilder;
    use glutin::prelude::*;
    use glutin::surface::{SurfaceAttributesBuilder, WindowSurface};
    use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use std::num::{NonZeroIsize, NonZeroU32};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, CS_OWNDC, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };

    pub(super) struct Context {
        context: Option<PossiblyCurrentContext>,
        surface: Option<Surface<WindowSurface>>,
        _display: Display,
        window: HWND,
    }

    impl Drop for Context {
        fn drop(&mut self) {
            drop(self.context.take());
            drop(self.surface.take());
            // SAFETY: our own window, made on this thread.
            unsafe { DestroyWindow(self.window) };
        }
    }

    pub(super) fn open() -> Result<(Context, glow::Context), String> {
        // SAFETY: a window of our own class, never shown; destroyed with the context.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "srl-editor-export\0".encode_utf16().collect();
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.style = CS_OWNDC;
            wc.lpfnWndProc = Some(DefWindowProcW);
            wc.hInstance = instance;
            wc.lpszClassName = class.as_ptr();
            // Fails harmlessly when an earlier export registered it.
            RegisterClassExW(&wc);
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                16,
                16,
                0,
                0,
                instance,
                std::ptr::null(),
            );
            let (Some(hwnd), Some(hinstance)) = (NonZeroIsize::new(window), NonZeroIsize::new(instance)) else {
                return Err(format!("no hidden window ({})", std::io::Error::last_os_error()));
            };
            let mut handle = Win32WindowHandle::new(hwnd);
            handle.hinstance = Some(hinstance);
            let handle = RawWindowHandle::Win32(handle);
            let made = (|| {
                let display = Display::new(RawDisplayHandle::Windows(WindowsDisplayHandle::new()), Some(handle))
                    .map_err(|e| e.to_string())?;
                let template = ConfigTemplateBuilder::new().compatible_with_native_window(handle).build();
                let config =
                    display.find_configs(template).map_err(|e| e.to_string())?.next().ok_or("no pixel format")?;
                let side = NonZeroU32::new(16).expect("16 isn't 0");
                let surface = display
                    .create_window_surface(
                        &config,
                        &SurfaceAttributesBuilder::<WindowSurface>::new().build(handle, side, side),
                    )
                    .map_err(|e| format!("no surface on the hidden window ({e})"))?;
                let context = display
                    .create_context(&config, &super::attributes(Some(handle)))
                    .and_then(|c| c.make_current(&surface))
                    .map_err(|e| format!("no OpenGL 3.3 context ({e})"))?;
                let gl = super::load(|s| display.get_proc_address(s))?;
                Ok((Context { context: Some(context), surface: Some(surface), _display: display, window }, gl))
            })();
            if made.is_err() {
                DestroyWindow(window);
            }
            made
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::draw::Rect;
    use crate::compose::{draw_plan, Layer, Picture, Step};
    use crate::project::Look;
    use std::sync::Arc;

    /// The graphics card draws a graded, looked, placed layer as the processor does (none here: skipped).
    #[test]
    fn matches_the_processor() {
        let Ok(mut gpu) = Headless::new() else {
            eprintln!("no graphics card: skipped");
            return;
        };
        let (w, h) = (320u32, 180u32);
        let rgba: Vec<u8> =
            (0..w * h).flat_map(|i| [(i % w) as u8, (i / w * 255 / h) as u8, ((i * 7) % 256) as u8, 255]).collect();
        let pixels = Picture { w, h, rgba: Arc::new(rgba) };
        // Dreamy (glow), Crisp (clarity, sharpen), Cinematic (grain, vignette, bars).
        let looks = Look::looks();
        let layer = |n: usize, to: Rect, alpha| Layer {
            pixels: pixels.clone(),
            part: [0, 0, w, h],
            to,
            alpha,
            colour: looks[n].1,
            look: looks[n].2,
            seed: 12345,
        };
        let full = Rect { x0: 0.0, y0: 0.0, x1: w as f64, y1: h as f64 };
        let small = Rect { x0: 40.5, y0: 20.25, x1: 200.0, y1: 110.0 };
        let n = |name: &str| looks.iter().position(|l| l.0 == name).unwrap();
        let (dreamy, crisp, cinematic) = (n("Dreamy"), n("Crisp"), n("Cinematic"));
        let plan = Plan {
            w,
            h,
            steps: vec![
                Step::Whole(layer(dreamy, full, 1.0)),
                Step::Over(layer(crisp, small, 0.6)),
                Step::Blend(vec![layer(cinematic, full, 0.3), layer(crisp, full, 0.7)]),
            ],
        };
        let cpu = draw_plan(&plan);
        let got = gpu.draw(&plan).unwrap();
        let most = cpu.rgba.iter().zip(&got).map(|(a, b)| a.abs_diff(*b)).max();
        eprintln!("{}: largest difference {most:?}", gpu.renderer);
        assert!(most.is_some_and(|d| d <= 1), "largest difference {most:?}");
    }
}
