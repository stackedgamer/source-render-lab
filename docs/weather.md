# Weather
Snow and rain drawn into the video by the capture layer over the game's own picture, like the depth effects (`capture.md`), so they blur with the world and show in the viewfinder. So far there is where the sky is open, and a check that shows it; nothing falls or settles yet. Why one grid per map: `decisions/0035`.

**Key files:** `runner/src/map_geometry/` (the map's shape without the game: `bsp.rs` faces, brush entities and BSP areas, `displacement.rs`, `props.rs` static props, `files.rs` the game's files), `runner/src/weather/open_sky.rs` (the grid, its file and cache), `runner/src/game/launch.rs` (`look_env` hands it to the layer); `capture/src/depth/open_sky.rs` (reading it), `depth/look.rs` (`Weather`), `depth/params.rs`, `shaders/depth.wgsl` (`shelter`, `open_sky`, `look_at`), `shaders/nv12.wgsl` (`apply_look`).

## Where the sky is open
- Per cell of the map seen from above, the height of the highest surface that shelters what is under it. Cells are 4 units, doubled until the map fits in 16M cells (japan, interloper: 8).
- What shelters: brush faces and displacements by their underside only (a roof by its ceiling, a rock leaning over by its underside); faces facing up never do: bhop_japan has a one-sided displacement floating over its ditch, facing up, that the game never draws from below. Static props either way up: models often have single-sided roofs and leaf cards. Trees shelter by their leaves, which come out as speckled patches.
- Left out: sky, nodraw, hint, skip and trigger faces, `tools/` textures (but `toolsblack`), triggers and volume brush entities (`UNDRAWN`), ones rendered invisible (rendermode 10), and the 3D skybox's miniature: everything in the BSP area `sky_camera` is in, when that isn't the spawn points' area.
- Made by the runner when a job needs it, from the map file and its models as the game finds them (the map's packed files, our game folder, the install's folders and archives; models not found are named in the job's log). Cached as `data/maps/<map>.open-sky`, made again when the map file's size or time changes. Made in 0.2-1.5 s (duster, lego2, japan, interloper), 9-28 MB.
- The file: `SRLOPEN1`, the map file's size and time (u64), the first cell's corner x, y and the cell's side (f32), columns and rows (u32), then a height per cell (i16, rows of rising y; -32768 open), little-endian.
- Maps of BSP version 19-21 (CS:S, TF2, DoD:S, HL2DM); others (Momentum's) say so in the log and get no weather.
- `srl-render open-sky <map> [picture.png]` makes it for a CS:S map (or finds it) and draws it: north up, lighter higher, black open.

## In the layer
- `SRL_CAPTURE_OPEN_SKY=<file>` (the runner sets it), read once into a buffer on the card.
- Per game frame, in `look_at` at half resolution: each point's place in the map from its distance and the clock's camera (position, angles, field of view), its facing from the depth as ambient occlusion has it. It is open when at or above its column's shelter (2 units' slack), read a cell and a half out along its facing (a wall goes by the column in front of it), at four points within 8 units turned per pixel and frame, so roof edges come out soft in the blend. The sky is open. The values sit in `look` after the depth of field's (`weather_base`).
- The check: a job's `"env": {"SRL_CAPTURE_OPEN_SKY_SHOW": "1"}` tints sheltered surfaces blue, in renders and in the viewfinder (the job's `env` goes to the open game too).
- Limits: the facing from the depth is rough on small detail; shelter is straight down (snow falling at a slant would soften the edges of high cover more than low).
