# Contributing
Thanks for helping. This file covers how the project is laid out, the rules every change keeps, and how a change is checked. Building: [docs/building.md](docs/building.md).

## Layout
- `app/`: the desktop app (Rust, Slint).
- `runner/`: the job runner: checks and renders files with the game (a library the app uses, plus `srl-render`).
- `editor/`: the video editor without its window (plus `srl-edit`).
- `capture/`: the Vulkan layer loaded into the game: frames, motion blur, the look effects, encoding. `capture/test-app/` is a small Vulkan program for testing it without the game.
- `clock/`: the game-time clock (preloaded on Linux, a DLL on Windows). `fastfiles/`: cheaper file reads from the install (Linux). `tickrate/`: the srl_tickrate Metamod plugin. `replay-plugin/`: the srl_replay SourceMod plugin.
- `css/`, `tf2/`, `dods/`, `hl2dm/`, `momentum/`: the game folders renders run from (only their config is in git).
- `release/`: Windows builds and packaging, and the privacy scan with its commit hook.
- `branding/`: the icon and name lockup, all drawn by `make.py`.
- `jobs/`: job files (`example.json`, `showcase.json`; your own test jobs there stay untracked). `measure/`: tools for comparing renders and measuring speed (`docs/testing.md`). `docs/`: how each part works (a good order: `capture.md`, `game-hooks.md`, `game-folder.md`, `replays.md`, `demos.md`, `runner.md`, `camera.md`, `app.md`, `editor.md`) and `docs/decisions/` (why things are the way they are).

## Rules every change keeps
- **`-insecure` always.** The game only ever starts with it; the layer and the clock refuse to act without it (`capture/src/config.rs`). Never weaken this.
- **One game at a time.** Never start a second copy. Close it with rcon `quit` before forcing it.
- **The user's game install is read-only.** The game runs from the project's game folder and writes only there.
- **Quality reference:** 64 samples at exposure 0.25; viewmodel, HUD, text messages and `cl_showpos` off; ragdolls off. These are the defaults; settings stay adjustable, never hardcoded.
- **"Changes nothing" means:** camera, movement and world stay the same; the weapon's animation may vary; audio matters less. Judge against the differences between two renders of the same thing, with the weapon hidden.
- **Speed numbers** only from a quiet machine with the game window left alone.
- **No personal details** in anything committed: no home or drive paths, user names, Steam IDs, machine names or screenshots of your desktop. `release/privacy-scan.sh` checks for them in `./check.sh`, and before every commit once you run `git config core.hooksPath release/hooks` in your clone.

## How code is written
- The smallest design that meets the need; abstract at the third real use. Search for code to reuse before writing.
- Organised by feature, with specific, consistent names; no `utils` or `helpers` dumping grounds. A file past about 300 lines gets split along a real seam.
- A one-line comment at the top of every file says what it's for; comments explain why, never what.
- Strict types; input is checked once, where it comes in. Every new dependency needs a stated, concrete benefit.
- Windows-only code sits beside Linux code (`cfg!(windows)`, `#[cfg(windows)]`), never replacing it.

## Docs
Docs describe how things are now. Change them in the same commit as the code they describe, rewritten in place rather than appended with dated notes; history is git's. A decision worth explaining gets a short record in `docs/decisions/`.

## Checking a change
1. `./check.sh`: formatting, lints (warnings are errors), tests, the Windows type-check, the C syntax, the docs' size budget, the privacy scan.
2. Run it and look: render something, or open the app. A change is done when the result on screen is right, not only when the check passes.
3. For a change meant to change nothing, render the same clip before and after (`"hash": true` in a job gives per-frame hashes) and compare (`docs/testing.md`).
4. Open a pull request; changes reach `main` through review.
