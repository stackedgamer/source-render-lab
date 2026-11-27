// The console programs we start (ffmpeg, ffprobe, reg, tasklist, taskkill): from the app on Windows, without a console window each.

use std::ffi::OsStr;
use std::process::Command;

/// A command for a console program. The app is a window program, so Windows would open a new
/// console window for every one it starts; there they get none. `srl-render` in a console keeps
/// sharing it (its Ctrl+C and output as before).
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    if !has_console() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(windows)]
fn has_console() -> bool {
    unsafe extern "system" {
        fn GetConsoleWindow() -> *mut std::ffi::c_void;
    }
    // SAFETY: no arguments; returns the console's window or null.
    !unsafe { GetConsoleWindow() }.is_null()
}
