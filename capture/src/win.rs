//! Windows-only helpers (the Linux build doesn't use this file).
//!
//! Plain kernel32 calls, declared here so the layer needs no extra crates.

use std::ffi::{CStr, c_char, c_void};

type HModule = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn K32EnumProcessModules(process: *mut c_void, modules: *mut HModule, cb: u32, needed: *mut u32) -> i32;
    fn GetProcAddress(module: HModule, name: *const c_char) -> *mut c_void;
}

/// The loaded modules of this process.
pub(crate) unsafe fn modules() -> Vec<HModule> {
    let mut mods: Vec<HModule> = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0u32;
    let bytes = (mods.len() * size_of::<HModule>()) as u32;
    if K32EnumProcessModules(GetCurrentProcess(), mods.as_mut_ptr(), bytes, &mut needed) == 0 {
        return Vec::new();
    }
    mods.truncate((needed as usize / size_of::<HModule>()).min(mods.len()));
    mods
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> HModule;
}

/// Windows has no LD_PRELOAD, so the layer loads the game-time clock itself
/// (clock/srl_clock.dll, path in SRL_CLOCK_LIB) when SRL_CLOCK_RATE is set, and
/// has it hook the engine (see clock/srl_clock_win.h). Called once, from the
/// game's vkCreateInstance, only in a process started with -insecure: when
/// recording, or for the live viewfinder (SRL_CLOCK_LIVE).
pub(crate) unsafe fn load_clock() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        if var("SRL_CLOCK_RATE").is_none() {
            return;
        }
        let Some(path) = var("SRL_CLOCK_LIB") else {
            log!("SRL_CLOCK_RATE is set but SRL_CLOCK_LIB isn't; no game-time clock");
            return;
        };
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let lib = LoadLibraryW(wide.as_ptr());
        if lib.is_null() {
            log!("can't load {path}; no game-time clock");
            return;
        }
        let install = GetProcAddress(lib, c"srl_clock_install".as_ptr());
        if install.is_null() {
            log!("{path} has no srl_clock_install; no game-time clock");
            return;
        }
        let install: unsafe extern "C" fn() -> i32 = std::mem::transmute(install);
        if install() == 0 {
            log!("the game-time clock didn't install (see its messages above)");
        }
    });
}

/// The first export called `name` in any loaded module, like dlsym(RTLD_DEFAULT).
pub(crate) unsafe fn find_export(name: &CStr) -> *mut c_void {
    for m in modules() {
        let p = GetProcAddress(m, name.as_ptr());
        if !p.is_null() {
            return p;
        }
    }
    std::ptr::null_mut()
}
