# Path trails
A line through the map along each runner's path, drawn into the video as part of the world: walls, props and players in front hide it, the motion blur streaks it like the rest. For a race (`race.md`) and for one replay. A race's name tags come in the same file: `name-tags.md`. Why the capture layer draws them, not the game: `decisions/0033`.

**Key files:** `runner/src/trails.rs` (the job's `trails`, the file of paths), `capture/src/trails.rs` (reading it, each frame's moment) and `trails/draw.rs` (the GPU side), `capture/shaders/trail.wgsl` (the drawing), `nv12.wgsl` (`add_trails`); the app: `app/src/trails.rs`, `app/ui/trails_settings.slint`.

## The job file
```json
"trails": {"colour": "speed", "behind": 6, "ahead": 1, "jumps": true}
```
- `true` (the defaults) or an object; absent or `false`: none. Shavit replays only (`.replay`, races too); demos and Momentum fail the check.
- `colour`: `"runner"` (default: a race's colours, `race.md`; one replay white), `"speed"` (horizontal speed, blue at or below 250 u/s through cyan, green, yellow to red at 1000; `speed_range` `[slow, fast]` moves the ends) or `"#rrggbb"` for all.
- `behind`: seconds of the way they came (3), or `"all"`. Never before the runner's start: a race's line-up (the zone exit, `race-start.md`), one replay's timer start; where they spawned or teleported in to start draws nothing. `ahead`: seconds of the way to come, drawn at about a third (0), or `"all"`.
- `width` game units (3), `glow` 0-1 (0.5: a halo out to 4 widths), `fade` (true: fades out toward its end behind, over `behind`; with `all` over what has been run so far), `jumps` (false: a ring on the ground where each jump left it, from the replay's ground flag and jump button, as the plugin plays the jump), `height` above the feet (24).
- In the player's own view the way behind is behind the camera; `ahead` shows the way to come there.

## How it works
- The runner writes `<out>.trails.txt` (`trails::file`): the look, the clip's game time every 5 ms of video (slow motion and freezes taken in), then per runner its tickrate, its point index when the video starts, its colour, its points (`x y z speed` at the trail's height; a negative speed, at least 0.1 so it never prints as `-0.0`, where a teleport ends and on every point up to the runner's start, so no segment reaches them) from where any can first show to where the last can, its jumps (none before the start) and its name tag. `SRL_CAPTURE_TRAILS` points the layer at it; `SRL_CLOCK_FOV=1` has the clock tell the layer each frame's camera (position, angles, field of view: `game-hooks.md`).
- The layer (`trails/draw.rs`), for every blended game frame of the recording: the frame's moment of the video (video frames so far plus its shutter step, as the clock counts them), each runner's point index then (`index at start + game time x tickrate`), and one instanced draw per runner of the segments in view (two per jump ring), into a picture of its own (RGBA half floats), joined by MAX so overlapping segments don't add up. The blend then lays it over the game frame before adding it in (`nv12.wgsl` `add_trails`, linear light), so it is blurred with the frame.
- Per pixel (`trail.wgsl`): each segment's box on screen is found in the vertex stage (cut at the near plane); the fragment finds where its view ray comes nearest the segment, how far that is from the line (a soft edge a pixel wide, the halo beyond), how old that point is (fade, ahead dimmer), and hides it behind the game's depth there (the layer's copy, read as distance like the depth effects; softly over 6 units, so a line touching a floor doesn't flicker). The core whitens a little, as a bright line does.
- The depth is copied as for the depth effects (`capture.md`); the trails need no depth effect on. Frames before the first copy, or without the clock's camera, go without.
- Clip space in WGSL has y up: naga flips it into Vulkan's (the first build drew every trail upside down).

## In the app
- Settings, TRAILS (CS:S replays and races, and My defaults): Path trails (a switch), then Colour (Runner, Speed), Behind (0-10 s, All) and Ahead (0-5 s, All), each with a box to type seconds past the slider (to 3600; All kept as -1), Width, Glow, Fade behind, Jump markers, and a ? card. One field bit (38) covers the section; saved as the job file's `trails`.
- The preview's test scene shows a stand-in: a line down the corridor in the chosen colours, width, glow and fade, rings for jump markers. The live viewfinder doesn't draw them (the layer draws trails in recordings only); the card says so.
- Test steps: `set trails`, `set trails_speed`, `set trails_jumps`, `set trails_behind <s>`.

## Checked (2026-11-28, clips `out/race/slice5/`)
- **The two ways** (bhop_fury race of 3, a high chase, 5 s): `spike-side-by-side.mp4`, beams from the plugin (left) beside the layer (right). Same paths, both hidden by the same pillar; the beams can't fade or show the way ahead, and recording fell from 30.4 to 16.1 video fps with 2 s of trail (15.3 with 30 s); the layer's 30.4.
- **Finished:** `fury-race-trails.mkv` (3 runners in their colours, 3 s behind, chase then a higher side view), `lego2-speed-trail.mkv` (one replay by speed, 6 s behind and 1 ahead, jump rings), `lego2-ahead-first-person.mkv` (the player's own view with 2 s ahead near the floor); from the app (`app/app-lego2-trails.mkv`, snaps `app/trails-on.png`, `trails-speed.png`).
- **Unchanged without trails** (hash mode against slice 4): edibles 6 s first person 63-312 of 360 frames identical between any two runs, old or new, audio identical; a fury race's chase 47 dB every pair, as before; camera files byte for byte. A replay's chase comes in two variants 31 dB apart that differ only in the runner's running animation (world and camera identical), the new build giving both.
- **Speed** (1080p60, 64 samples, the fury clip): no trails 30.4-32.1 video fps run to run, before and after; 3 runners 2 s behind 30.4-32.0; all of every path, ahead too, rings, by speed 29.6.
