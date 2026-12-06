// Windows: started as administrator, the app reopens itself as a normal program through the desktop (Explorer), so
// renders need no machine-wide registry entry for the capture layer (runner's game/elevation.rs, docs/windows.md).

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Hands the command line from the elevated copy to the normal one (Explorer passes none), and tells the
/// normal one it was reopened, so a PC where everything runs elevated (UAC off) doesn't reopen it forever.
fn note() -> PathBuf {
    std::env::temp_dir().join("source-render-lab-reopen.json")
}

/// The app's command line. Elevated, and not just reopened: reopens the app through Explorer and exits.
pub fn args_or_reopen() -> Vec<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let note = note();
    let fresh = std::fs::metadata(&note)
        .and_then(|m| m.modified())
        .is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or(Duration::MAX) < Duration::from_secs(30));
    if fresh {
        let passed: Option<Vec<String>> = std::fs::read_to_string(&note)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| serde_json::from_value(v["args"].clone()).ok());
        let _ = std::fs::remove_file(&note);
        return if args.is_empty() { passed.unwrap_or_default() } else { args };
    }
    // Reopened by an elevated Explorer it would be elevated again, after a second "Open File" warning for nothing.
    if !srl_runner::game::elevation::elevated() || srl_runner::game::elevation::shell_elevated() {
        return args;
    }
    let Ok(exe) = std::env::current_exe() else { return args };
    if std::fs::write(&note, serde_json::json!({ "args": args }).to_string()).is_err() {
        return args;
    }
    // Explorer, started from an elevated program, asks the desktop's own (normal) Explorer to open the file.
    match std::process::Command::new("explorer.exe").arg(&exe).spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => {
            eprintln!("couldn't reopen as a normal program: {e}");
            let _ = std::fs::remove_file(&note);
            args
        }
    }
}
