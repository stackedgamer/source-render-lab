# capture
The Vulkan layer loaded into the game. It runs inside the game's process: a panic or a SIGPIPE kills the game.
- Nothing may act in a process started without `-insecure` (`config.rs`).
- Frames go to ffmpeg strictly in order; the game waits, frames are never dropped. After any change: `SRL_CAPTURE_OUT=out/t.mkv capture/capture.sh target/release/test-app 300 1280 720 -insecure`, then `python3 -I capture/test-app/check_frames.py out/t.mkv`, then a short real render.
- Windows code goes next to Linux code (`#[cfg(windows)]`, `win.rs`), never replacing it.
- Deeper context: `docs/capture.md`, `docs/game-hooks.md`.
