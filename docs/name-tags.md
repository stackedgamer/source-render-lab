# Name tags
A race's runners each with their name over their head, in the world: walls hide it, it moves with them, the blur streaks it. Drawn by the capture layer with the path trails (`trails.md`), so a race can have tags with or without trails.

**Key files:** `runner/src/name_tags.rs` (each tag's picture), `runner/src/trails.rs` (the file the layer reads), `runner/src/overlay/mod.rs` (`Which::Tags`: its look), `capture/src/trails.rs` (reading tags), `capture/src/trails/draw.rs` (drawing them), `capture/shaders/tag.wgsl`; the app: `app/src/overlays.rs`, `app/ui/settings.slint` (OVERLAYS), `app/ui/overlay_page.slint`.

## The job file
```json
"overlays": {"tags": {"style": "runner", "size": 0.5, "background": "pill"}},
"replays": [{"file": "a.replay", "name": "Run 2763 · shift"}, "b.replay"]
```
- `overlays.tags`: an overlay like speed or keys, the same fields (`runner.md`) but no place: `style` `white` (its `color`), `runner` (each runner's colour) or `place` (1st, 2nd, 3rd as they run in `places`, three colours, gold, silver, bronze by default; the rest and before the start `color`), `font`, `size` (0.5 default), `color`, `background` (`pill` default), `darkness` (0.55), `outline`, `opacity`; `x`/`y` are ignored. Races only; one replay draws none.
- A runner's `name` in `replays` (up to 64 characters); without one, the file's name.

## How it works
- The runner draws each tag once at the video's size (the overlays' text, `overlay/text.rs`, the whole overlay's opacity taken in) and writes it after that runner's points in `<out>.trails.txt`: `tag w h dz` (dz: from the points up to the tag's bottom edge, 84 units over the feet) and `px` with its premultiplied pixels in hex. Without trails the file still comes (look flag 8: no lines), its points covering the clip.
- The layer keeps the texels (premultiplied linear) in the trails' buffer and, for every blended game frame, puts each tag pixel for pixel on screen, its bottom edge centred over where the runner is at that moment (between two ticks), laid over the trails (not joined by MAX), hidden where the game's depth is nearer than the head (softly over 8 units). A tag within 64 units of the camera is left out: the player's own view of that runner.
- **By place** (`overlay/race.rs` `places`): every 0.02 s of game time each runner's place is 1 + how many others reached the spot it is on sooner after the start (the Gap's matching; at its finish held, so finishers rank by time; another route counts as behind; 0 before its start). A new order shows only once it holds 0.4 s, dated back to where it began, so runners side by side don't blink (bhop_fury's three: none for 2 s after the start, then three changes in 10 s). The file gets the tag in each place's colour (`pxplace`, 1st to 3rd) and `places g p ...` (from game second g place p); the layer picks the picture by the place at the frame's game time. The viewfinder works them out on its line-up.
- A runner's points before their start are in the file for the tag (a runner standing in the zone has one) but no line is drawn through them (`trails.md`).

## In the app
- OVERLAYS, under Gap (races and My defaults): **Name tags**, a switch and **Edit ›**: Style (White, Their colour, By place: then **Places**, three dots opening the colour picker), font, size, colour, opacity, outline, background, darkness; no position. Field bit 39. The names are the race rows' (`replays` with `name`). The preview shows stand-ins ahead down its corridor (`stage.slint` `TagFrame`, `overlays.rs` `tag_stand_ins`): the selected race's runners but the followed one, at most three (My defaults: "Runner 2", "Runner 3"), in the tags' look at their size in the video; a click opens the page. The live viewfinder draws them as they render, with the trails (`trails.md`).
- Test steps: `set tags`, `set tags_style n`. Resetting a Gap or Name tags field now resets to its own default (it took the Timer's).

## Checked (2026-11-29, `out/race-help/tags.mkv`, by place `out/race-live/places.mkv`)
- By place, the same race 1-12 s: at 3.5 s titan gold, fury.dem silver, shift bronze; from 4.2 s shift gold; the open game at 4.5 s the same; the preview's stand-ins gold and silver.
- bhop_fury, a race of 3 with SourceJump's zone, a chase 260 units back, 2 s of trails: each name over its runner in their colour on a dark pill, the followed one's too; the two others' tags over the block hiding their bodies; before the start no trail, from the zone exit on each runner's own.
