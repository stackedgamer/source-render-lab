// Windows: as administrator the Vulkan loader ignores VK_ADD_LAYER_PATH and the user's registry list (docs/windows.md),
// so for that game the capture layer is listed in the machine's own list, which it always reads, and taken off after.

use std::path::{Path, PathBuf};

/// True when this process runs elevated ("Run as administrator", or any program with UAC off).
#[cfg(windows)]
pub fn elevated() -> bool {
    // SAFETY: the pseudo-handle of this process, which needs no closing.
    token_elevated(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() })
}

/// True when the desktop's Explorer runs elevated too (UAC off, or Explorer restarted as administrator), so
/// whatever it opens is elevated as well.
#[cfg(windows)]
pub fn shell_elevated() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    // SAFETY: plain Win32 calls; the process handle is closed here.
    unsafe {
        let shell = GetShellWindow();
        let mut pid = 0u32;
        if shell == 0 || GetWindowThreadProcessId(shell, &mut pid) == 0 || pid == 0 {
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            return false;
        }
        let elevated = token_elevated(process);
        CloseHandle(process);
        elevated
    }
}

#[cfg(windows)]
fn token_elevated(process: windows_sys::Win32::Foundation::HANDLE) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::OpenProcessToken;
    let mut token: HANDLE = 0;
    // SAFETY: plain Win32 calls on a process handle the caller holds, with buffers of the sizes passed.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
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

#[cfg(not(windows))]
pub fn shell_elevated() -> bool {
    false
}

/// The loader's machine-wide list of explicit layers: a DWORD 0 named after each manifest's full path. Explicit layers
/// load only when asked for by name (the game's VK_LOADER_LAYERS_ENABLE), so no other program picks ours up.
const LAYERS_KEY: &str = r"HKLM\SOFTWARE\Khronos\Vulkan\ExplicitLayers";

/// The capture layer listed in the machine's registry for one game; dropped, the entry goes. A crash leaves it, which
/// loads nothing by itself, and the next elevated render writes the same entry again.
pub struct LayerListing {
    manifest: PathBuf,
}

/// Lists the layer's manifest when this process is elevated (nothing to do otherwise).
pub fn list_layer(manifest: &Path) -> Result<Option<LayerListing>, String> {
    if !elevated() {
        return Ok(None);
    }
    let name = manifest.display().to_string();
    if !reg(&["add", LAYERS_KEY, "/v", &name, "/t", "REG_DWORD", "/d", "0", "/f", "/reg:64"]) {
        return Err(format!(
            "Source Render Lab is running as administrator, where the game only finds the recorder through the \
             machine's registry, and it couldn't write there ({LAYERS_KEY}): start it normally, not as administrator"
        ));
    }
    Ok(Some(LayerListing { manifest: manifest.to_path_buf() }))
}

impl Drop for LayerListing {
    fn drop(&mut self) {
        let name = self.manifest.display().to_string();
        let _ = reg(&["delete", LAYERS_KEY, "/v", &name, "/f", "/reg:64"]);
    }
}

fn reg(args: &[&str]) -> bool {
    crate::child::command("reg")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
