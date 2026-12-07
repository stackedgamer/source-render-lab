# The 3D skybox in haze and weather
A map's 3D skybox (the miniature its `sky_camera` films at 1/16, drawn behind the world: lego2's skyline, japan's mountains) is part of the world in the haze and the settled snow, not sky: it fades into a snowstorm by its own distance and its tops take snow, while the sky behind it keeps the haze's Sky setting. Why: `decisions/0043-skybox-scenery.md`.

## How
- **Its depth** (`capture/src/depth/track.rs` `sky_due`, `snapshot.rs` `sky_snapshot`): Source draws the skybox into the scene's depth first, then clears it for the world. With `SRL_CAPTURE_SKYBOX` set, the first clear in a frame of what that frame drew (inside a pass, or a new pass that clears it) is copied first, into its own image. A frame without one (indoors the game skips the skybox) reads none (`track::sky_fresh`). `SRL_CAPTURE_DEPTH_DUMP` saves it as `<present>.skydepth.pgm` beside `depth.pgm`.
- **Scenery:** where the world's depth is sky and the skybox's isn't, a point's distance is the sky's (near x 1e6) plus the skybox's own (its miniature's units; `depth.wgsl` `scene_distance`, read back by `scenery`): every other effect still takes it as sky (above `SKY`), falling snow and rain included, which draw in front of it as before.
- **Haze** (`haze_amount`): the scenery fades as the world would at its distance x `skybox_reach` = 1 + (scale - 1) x `haze_skybox` (0: as near as the miniature, 1: its real distance). The default 0.25 (x4.75 at scale 16): lego2's towers stand faint behind the city in a storm; x1 showed them darker than the hazed city in front, x8.5 and up nearly gone, as when it was sky.
- **Settled snow** (`settled.wgsl` `scenery_snow`): no open-sky grid covers the miniature, but this far off its facing tells a top from a wall: from the scenery's distances at the pixels beside (the nearer side at edges), snow as the world's on what faces up (`snow_amount`, all open), in patches at the miniature's own scale (`snow_noise` at the eye / scale plus the point: the skybox camera's place but for the sky_camera's origin, a constant), so they read as the world's from afar and stay put. Lit by the open surfaces' light, as the world's snow where its own isn't known (`depth.wgsl`, the sky branch). Worked out afresh on every blended frame (not carried: `kept_snow` leaves it).
- **The runner** (`game/sky_camera.rs`) reads the map's `sky_camera` scale (16 if unset) into `SRL_CAPTURE_SKYBOX` when haze or weather is on; `haze_skybox` (`SRL_CAPTURE_HAZE_SKYBOX`). The app: Distance haze › Skybox.

## Checked
- The skybox's depth on lego2 (run1927, its skyline) and bhop_japan (run418, the mountains): only the miniature, the rest empty.
- lego2 in snow, overcast, haze 1.5 over all the sky: as sky (gone), then x1, x4.75, x8.5, x16. japan, settled snow without haze: snow on the mountains' ridges and gentler slopes, the rock faces bare.
- A job with snow and haze only: the runner found the map's sky_camera (scale 16) and the layer logged "the 3D skybox's scenery at 4.75 times its distance".

## Not known yet
- The parameters are 252 of the 256 bytes Vulkan promises (`params.rs`): the next one needs a word freed. The skybox pass's near plane is taken as the world's; if it differs, distances scale by the ratio (the reach slider covers it). Christmas lights stay off the scenery; Windows untested.
