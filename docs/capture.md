# Capture layer
How a frame gets from the game into the video: the Vulkan layer, motion blur, frame skipping, encoding.

**Key files:** `capture/src/` — `lib.rs` (entry), `layer.rs` (loader plumbing), `present.rs` (swapchains, which presents count), `capture.rs` (GPU conversion per frame, blending), `gpu_resources.rs` (pipelines, slots, blend buffer), `encoder.rs` (ffmpeg and the writer thread), `config.rs` (settings), `jitter.rs` (edges from the blur), `shutter.rs` (shutter shape), `clock_link.rs` (which frames count), `image_log.rs`, `depth.rs` + `depth/` (the depth and its effects), `tone.rs` (colour), `trails/` (`trails.md`). Shaders: `capture/shaders/` `nv12.wgsl` (+ `bounce.wgsl`), `depth.wgsl`. Manifests: `capture/manifest/{linux,windows}/`. `capture/capture.sh <program>` enables the layer for any program; `capture/test-app/` stands in for the game (`check_frames.py`: every frame once, in order).

## How it works
- Per present, a compute shader converts the frame to NV12 (or P010, 10-bit) on the GPU, into a host-visible buffer (viewfinder: the card's); the game presents as normal; a writer thread streams it into an `ffmpeg` pipe. Three frames in flight (`SLOTS`) overlap game, GPU and encoder. A slow encoder makes the game wait: no frame dropped.
- **Motion blur** (SVR's): the game runs at fps × N (`host_framerate`). Of each N game frames, the first K = N × exposure are added into a float buffer in linear light (`accumulate`), the K-th is converted to NV12 (`resolve`) and sent. Blend-only frames have their own command buffers, never waiting on the encoder. Each counts equally, or fading in and out over `SRL_CAPTURE_SHUTTER_FADE` of the exposure (1: a bell; `shutter.rs`, `decisions/0028`): streaks fade out at their ends.
- **Frame skipping:** the N − K frames outside the shutter are covered by one long game frame (`host_framerate` = rate / (N − K), via srl_tickrate). A video frame is K + 1 game frames. Needs the clock and srl_tickrate; without them every frame is drawn. Off: `SRL_CAPTURE_BLUR_SKIP=0`.
- **Edges from the blur** (`jitter.rs`, off by default; `decisions/0027`): the scene's draws (window-sized passes with a depth buffer) get the viewport shifted within `SRL_CAPTURE_JITTER` px, a new point each game frame (K lattice points, any K frames in a row each once), grown 1 px at the edges. The blend smooths edges. A frame starts at the first clear of that depth after scene drawing. No cost.
- **Which presents count**: the clock says (`srl_present_role()`); DXVK presents from its own thread.
- **No GPU wait:** `mat_forcehardwaresync 0` (`autoexec.cfg`). Else the engine waits for the GPU each frame. Same frames, 10-30% faster.
- Recording starts on the frame the engine's movie wav appears (`SRL_CAPTURE_START_FILE`, any case): audio and video start together.

## Settings (environment, read once at start)
| Variable | Default |
|---|---|
| `SRL_CAPTURE_OUT` | unset: the layer does nothing (but the viewfinder) |
| `SRL_CAPTURE_VIEWFINDER` | 1: look effects in the window, room for all (strengths re-read from `SRL_CAPTURE_LOOK_FILE`); `_SNAP=<file>`, `_SNAP_EVERY` |
| `SRL_CAPTURE_FPS` | 60 |
| `SRL_CAPTURE_BLUR_MULT` / `SRL_CAPTURE_BLUR_EXPOSURE` | 1 (no blur) / 0.5; the runner passes the default 64 / 0.25 |
| `SRL_CAPTURE_BLUR_SKIP` | 1 |
| `SRL_CAPTURE_BITS` | 8 (NV12); 10: P010 (the runner's `bit_depth`) |
| `SRL_CAPTURE_SHUTTER_FADE` | 0 (equal weights), to 1 (`shutter_fade`) |
| `SRL_CAPTURE_JITTER` | unset; the shift's spread in px, to 1 (`blur_antialias`) |
| `SRL_CAPTURE_ARGS` | ffmpeg output options; the runner picks them (below) |
| `SRL_CAPTURE_FFMPEG`, `SRL_CAPTURE_FRAMES`, `SRL_CAPTURE_START_FILE` | `ffmpeg`, unlimited, unset |
| `SRL_CAPTURE_LOG_IMAGES=1` | logs the images the game draws into |
| `SRL_CAPTURE_AO=<strength>` (`_RADIUS`, `_SHOW=1`), `SRL_CAPTURE_DOF=<strength>` (`_FOCUS` units/auto), `SRL_CAPTURE_HAZE=<density>` (`_START`, `_COLOUR` rrggbb/auto), `SRL_CAPTURE_SHAFTS=<strength>` (`_LENGTH` 0.5, `_COLOUR`, `_SUN` x y z: none without it), `SRL_CAPTURE_BOUNCE=<strength>` (`_RADIUS`, `_SHOW=1`), `SRL_CAPTURE_GAP_FILL=1` (job `env`) | the depth's effects (below), each off unless set by the runner's settings of the same names; SHOW: only the effect |
| `SRL_CAPTURE_TONE` | unset; the colour (below) |
| `SRL_CAPTURE_DEPTH_DUMP=300,900` / `SRL_CAPTURE_DEPTH_COST=1` | debugging the depth (below): saves depth (`.pgm`, raw `.f32`) and frame at those presents / reads depth at every present and logs the GPU time |

## The game's depth buffer
- DXVK draws the scene into one depth image the window's size (`D24_UNORM_S8_UINT` on NVIDIA, 4 samples with MSAA). `depth/track.rs` watches image creation, dynamic rendering, draws and depth clears and takes the window-sized depth image with the most draws (ReShade's rule).
- The game clears it before the present (after the 3D skybox, in rect clears for replays, fully after a few last draws in demos), so it is copied in the game's command buffer before a clear that would erase most of it and at a pass's end (a clear inside a pass: ended, copied, resumed loading), if it holds 1/3 of last frame's most draws: the 3D skybox, drawn first, can outnumber a few walls (lego2: 22 to 14; at 3/4 its occlusion showed through). The last copy is read; a frame with none reads the one before. Water too.
- `SRL_CAPTURE_DEPTH_DUMP` writes `<out>.<present>.depth.pgm` and `.colour.ppm`. With no effect (nor `SRL_CAPTURE_JITTER`), draws aren't watched.
- Cost (1080p, 4x MSAA): a copy 0.16 ms of GPU (0.05 without MSAA); reading it 0.12 ms (`SRL_CAPTURE_DEPTH_COST`).
- **The effects** (`depth/look.rs` settings, `params.rs`, `shaders/depth.wgsl`; weather: `weather.md`), all off. At each present the video uses, the depth is read at half resolution; `follow` updates what is kept between frames (focus, haze colour; a dump logs them), `look_at` the per-point effects. Camera: the clock's fov, pitch, roll (`game-hooks.md`), else fov 90 at 4:3; near plane 7.
- **Ambient occlusion**: 6 samples per point on a spiral turned every frame (the blur hides the grain); each frame multiplied by it in linear light before blending.
- **Distance haze**: each frame mixed toward a colour by 1 - 2^(-density x (distance - start) / 1000). Depth 1 (sky, 3D skybox) gets the far amount near the horizon, gone 20 degrees up. Auto colour (32x32 grid): the sky's just above the horizon plus the scene's by haze amount at a tenth (indoors the far walls decide), followed over ~1 s.
- **Light shafts**: the sun's direction and colour from the map's `light_environment` (the runner, `game/sun.rs`); `follow` places it on screen with the clock's view (fading out half a picture off screen). Once per video frame, half resolution: the sky (by the depth) near the sun, blurred toward it in two passes of 24 taps, added in its colour.
- **Bounced light** (`decisions/0030`): once per video frame on the blended frame, half resolution, from the last game frame's surfaces (`look_at` keeps them): one bounce, no shadows.
- **Gap fill** (`decisions/0031`): each blended frame smeared along each point's one-step motion; helps below 64 samples.
- **Colour** (`tone.rs`; no depth): the editor's curves (`srl_runner::colour`, 256 points a channel), saturation and vibrance on each output pixel as sRGB (`nv12.wgsl` `grade`), the buffer written by each video frame's commands. No sharpening.
- **Depth of field**: once per video frame on the blended frame: half resolution, a thin lens (1 - focus / distance, the band within 20% sharp) up to strength x 0.5% of the height, 40 taps gathered where a tap's blur reaches, no far tap over a sharper near point; a point is its 2x2's nearest pixel; `resolve` mixes per pixel from the points nearest its distance; auto focus: on a camera path the followed player (the clock's), else the centre over 0.3 s. Alone it reads the last blended frame's depth.
- Cost (4x MSAA, 64 x 0.25; video fps): lego 77.7 off, ambient occlusion 53-56, haze 56.8, depth of field 65, all three 53.4; light shafts (hyperion) 61 against 49, mostly the depth copy; bounced light: `decisions/0030`.

## Encoding
- Default NVENC HEVC, p5, tune hq, VBR CQ 16 with `-b:v 0 -maxrate 200M`, spatial/temporal AQ, lookahead, B-frames, BT.709 tags: 47-55 Mbit/s at 1080p60. The runner picks the first working one of NVENC, AMF, Quick Sync, VAAPI, libx265 (a 1 s test encode); `SRL_ENCODER=h264` or a name overrides (`decisions/0005-encoding.md`).
- **10-bit** (`bit_depth` 10, `decisions/0026-ten-bit.md`): P010 from the layer; an HEVC encoder whose `ffmpeg -h encoder=` lists `p010le` or `yuv420p10le`, given that `-pix_fmt` (else ffmpeg quietly makes 8-bit); H.264 fails the check; hash mode's lossless copy is HEVC.
- With overlays, the runner adds its overlay frames (a local socket) as a second input and an `overlay` filter to the layer's ffmpeg (`runner.md`).
- Recorded to `<out>.video.mkv` first (playable after a crash), then muxed (`.mp4`/`.mov`: `+faststart`, the `hvc1` tag).

## Invariants
- Records nothing in a process started without `-insecure` (`config.rs`, `started_insecure`). Never weaken this.
- Frames reach ffmpeg strictly in order; the game blocks rather than drops (`capture.rs`, slots). Checked by `capture/test-app/check_frames.py`.

## Gotchas
- NVENC CQ needs `-b:v 0` and `-maxrate` (`0005`). `h264_nvenc` with lookahead lost a frame; H.264 settings leave lookahead out.
- The writer blocks SIGPIPE on its thread: a dead ffmpeg must not kill the game.
- Limits: only the first swapchain of a present, 8-bit BGRA/RGBA only, stops if the window size changes.
- Windows: the manifest's library path needs backslashes (else the loader's error 87).

**Decisions:** `0001-vulkan-layer`, `0002-blur-defaults`, `0003-frame-skipping`, `0005-encoding`, `0006-no-reprojection`, `0022-ambient-occlusion`, `0023-depth-of-field-and-haze`, `0025-light-shafts`, `0026-ten-bit`, `0027-edges-from-blur`, `0028-soft-shutter`, `0030-bounced-light`, `0031-gap-fill`.
