# Christmas lights
Strings of coloured bulbs drawn by the capture layer under the edges of roofs, ledges and walls' tops where the sky is open: part of the world, so walls hide them and motion blur streaks them. In renders only. The rest of the weather (the open-sky grid, settled snow): `weather.md`. Why drawn this way: `decisions/0041`.

**Key files:** `capture/shaders/decor.wgsl` (the lights), `settled.wgsl` (`snow_pixels` runs them), `nv12.wgsl` (`apply_look`: added to the picture), `capture/src/depth/look.rs` (`Weather::lights`, `decor_at`), `depth/read.rs` (their moment); `runner/src/weather/settings.rs`; the app's `ui/weather_page.slint`, `src/look.rs`.

## In the layer
- `SRL_CAPTURE_WEATHER_LIGHTS=<amount>` (0-1, with the map's `SRL_CAPTURE_OPEN_SKY`; alone it turns the weather's part of the layer on, without the plain frame).
- Per full-resolution pixel, each game frame of the recording, in the settled snow's pass (`pixel_decor`), from the open-sky file's top surfaces, so they stay put in the map:
- **Strings:** an upright face (by the depth's facing) just under the edge of the top behind it (read most of a cell back, so the cell's centre is clear of the edge; facing up within 0.3 per unit), with a drop of 40 units or more in front (a roof, a ledge, a wall's top; not a step), takes a string along the face: hooks 48 units apart, sagging 4 units between them, a dark wire (0.12 units, at least a pixel and fainter by as much), bulbs every 12 units hanging 1.8 under it, 1.4 units across (one smaller than a pixel drawn a pixel wide and fainter, so far ones don't sparkle), each lighting the face round it (over about 10 units). Which spans hang: per span by a hash against the amount. The face's heading is snapped to the nearest 45 degrees: the place along it is measured from the map's origin, so the depth's facing wobbling by a degree made bulbs jump tens of units between frames (on a face at an odd angle they sit a little closer, steadily).
- What takes them: the grid's tops are the map's brushes, displacements and static props but trees (a big rock, a crate or a prop house strung like a brush roof); never leaves in a crown (a pixel that looks like foliage: a bush's cards can be a top; tested only there, as bulbs under any edge blinked out with the view). Trees' crowns once glowed in patches from bulbs scattered through them, a bulb whole only where a leaf card crossed it: dropped, it read as coloured blotches.
- Colours: red, green, blue, amber, warm white, per bulb. Most breathe slowly (0.75-1, each at its own pace); one in eight blinks. By the clock's game time (slow motion slows them), as falling snow moves.
- Only where the sky is open (faded in from 0.05 to 0.4 open), never on a player (`in_player`).
- Stored per pixel in one word (light square-rooted at a quarter, 8 bits a channel, and the wire's shade) after the kept snow; `apply_look` darkens by the wire and adds the light after ambient occlusion, before haze.

## Settings
- The job's `"weather": {"lights": 1}` (with or without snow, overcast, falling). The app's Look › Weather: Christmas lights, 0-100% (video only; test step `set lights <amount>`).

## How it looks (`out/weather/lights/`, local)
- lego2 (`lego2-pan.mkv`, `lego2-run.mkv`, overcast; `lego2-sun.mkv`): every block's edge in the courtyard strung, sagging wires and bulbs reading clearly close by, coloured glow on the walls under them; far off a line of coloured points. Japan (`japan-corridor.mkv`, `japan-shots.mkv`): the walls' tops, the doorway's lintel and the jump blocks strung. None on the player.
- A glitter on settled snow was tried and left out: lit snow is at or near white, so it never showed.
- Cost: not measured on a quiet machine.
