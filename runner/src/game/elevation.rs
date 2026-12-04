// Windows: whether this process runs as administrator, where the Vulkan loader ignores the variables that add the
// capture layer (docs/windows.md); the app reopens itself as a normal program, a render refuses.

/// True when this process runs elevated ("Run as administrator", or any program with UAC off).
#[cfg(windows)]
pub fn elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = 0;
    // SAFETY: plain Win32 calls on this process's own token, with buffers of the sizes passed.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(token, TokenElevation, &mut e as *mut _ as *mut _, size, &mut len) != 0;
        CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn elevated() -> bool {
    false
}

/// What a render says when it can't record because of it.
pub const REFUSAL: &str = "Source Render Lab is running as administrator, where Windows doesn't let it record the \
     game: close it and start it normally (not with \"Run as administrator\", and that box unticked on the \
     Compatibility tab of the program's Properties)";
