# Source Render Lab
A desktop app that renders Source game recordings (shavit replays, player demos, SourceTV demos) into videos with SVR-style motion blur, CS:S first, and cuts them together in its own editor. Intent: `docs/VISION.md`. Work order: `docs/ROADMAP.md`.

## Commands
- check (fmt, clippy -D warnings, tests, the Windows type-check, Python in measure/, C, doc budget, privacy scan): `./check.sh`
- build: `cargo build --release`; the app: `./target/release/srl-render-app [files]` (`--edit video.mkv`)
- export an editor project: `./target/release/srl-edit export project.json out.mkv [youtube|original|size:10]`
- render: `./target/release/srl-render jobs jobs/example.json` (`--check`, `--json`); one file: `srl-render render <file> <out.mkv> [range]`; `srl-render --help` for the rest
- drive the app without touching the screen: `SRL_APP_TEST="...; snap out/a.png; quit"` (`docs/app.md`)
- the downloads, built on Linux: `release/windows-build.sh` + `windows-package.sh`, `release/linux-build.sh` + `linux-package.sh` (`docs/release.md`)
- game-side builds: `clock/build.sh`, `fastfiles/build.sh`, `replay-plugin/build.sh`, `tickrate/build.sh` (needs `downloads/sdk`)

## Layout
- `app/` — the desktop app (Rust, Slint); `branding/` — the icon and name lockup, all drawn by `make.py`; `capture/` — the Vulkan capture layer, its manifests and test app
- `clock/` — game-time clock (preloaded / DLL); `fastfiles/` — cheaper reads from the install (Linux, preloaded); `tickrate/` — srl_tickrate Metamod plugin; `replay-plugin/` — srl_replay SourceMod plugin
- `release/` — Windows builds and packaging, the privacy scan and its commit hook; `runner/` — the job runner (Rust library + `srl-render`); `editor/` — the video editor without its window (+ `srl-edit`); `measure/` — comparing and measuring tools; `jobs/` — job files (`example.json`, `showcase.json`)
- `css/` — the CS:S game folder, `tf2/`, `dods/`, `hl2dm/`, `momentum/` — TF2's, DoD:S's, HL2DM's, Momentum's (only our config files tracked)
- local only, untracked: `data/` (replays, demos), `downloads/`, `out/` (renders), `win-tools/` (Windows); your own test jobs in `jobs/`, reference renders in `reference/`, plans in `docs/plans/`, Windows test round notes in `release/`, private terms in `release/private-terms.txt`

## Where to look
- Capture, blur, encoding: `docs/capture.md`. The clock, srl_tickrate, fast files: `docs/game-hooks.md`.
- The game folder, configs, maps, MSAA: `docs/game-folder.md`.
- Replays (plugin, start, footsteps, sync): `docs/replays.md`; several in a video (race): `docs/race.md` (starts: `docs/race-start.md`; name tags: `docs/name-tags.md`; follow shots, the gap: `docs/race-follow.md`); path trails: `docs/trails.md`; weather: `docs/weather.md` (+ `-falling`). Demos and SourceTV: `docs/demos.md`; demos made into replays: `docs/demo-to-replay.md`.
- The runner, job files, JSON events: `docs/runner.md`. Camera paths and slow motion: `docs/camera.md`. The app: `docs/app.md` (maps and runs from the web: `docs/app-web.md`). The editor: `docs/editor.md` (its edits: `docs/editor-edits.md`; its screen: `docs/editor-screen.md`; its Camera page: `docs/editor-camera.md`; its viewer: `docs/editor-viewer.md`; files, sound, export: `docs/editor-media.md`).
- Proving a change changes nothing, measuring speed: `docs/testing.md`. Windows: `docs/windows.md`; release builds: `docs/release.md`.
- Why things are so: `docs/decisions/` (by file name). Work in progress: `docs/plans/` (local). For users: `README.md`, `docs/guide.md`, `docs/building.md`, `CONTRIBUTING.md`.

## Hard rules
- **GitHub:** the project lives in its GitHub repository. Work on a branch and open a pull request; never push to `main`, push at all, or post anything (issues, comments, releases) without the maintainer's explicit OK.
- **`-insecure` always.** The game only ever starts with it; the layer and the clock refuse to act without it (`capture/src/config.rs`). Never weaken this.
- **One CS:S at a time.** Never start a second copy, not even for speed tests. Close it with rcon `quit` before forcing it.
- **The real CS:S install is read-only;** the game runs from `css/cstrike` and writes only there.
- **Quality reference:** 64 samples at exposure 0.25, viewmodel, HUD, text messages and `cl_showpos` off, ragdolls off. These are the defaults; settings stay adjustable, never hardcoded.
- **Match standard:** a change that "changes nothing" keeps camera, movement and world the same; the weapon's animation may vary; audio matters less. Judge against run-to-run noise, weapon hidden (`docs/testing.md`).
- **Speed numbers** only from a quiet machine with the game window left alone.
- **Plain words:** results are judged, not internals. Say what a change means for the video first.
- **Everything committed is public and holds nothing personal** (home paths, names, hardware, Steam IDs, screenshots, private notes). `release/privacy-scan.sh` checks it in `./check.sh` and before every commit (`git config core.hooksPath release/hooks`, once per clone); personal terms go in the untracked `release/private-terms.txt`. Anything personal stays in the local, untracked places above.
- Docs change in the same commit as the code they describe; run `./check.sh` (it includes the doc budget) before closing work.

## Engineering standard
- Smallest design that meets stated needs; abstract at the third real use. Search for reusable code before writing.
- Organize by feature. Specific, consistent names; no utils/helpers/shared dumping grounds. Files past ~300 lines get split along a real seam.
- One-line purpose comment per file; comments explain why, never what.
- Strict types; validate input once at the boundary. Every new dependency needs a stated, concrete benefit.
- Nothing is done until `./check.sh` passes and the change has been run and observed (a render, the app on screen).
- Current-state docs are rewritten in place, never appended with dated entries; history is git's.
