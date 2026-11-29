# Name tags
A race's runners each with their name over their head, in the world: walls hide it, it moves with them, the blur streaks it. Drawn by the capture layer with the path trails (`trails.md`), so a race can have tags with or without trails.

**Key files:** `runner/src/name_tags.rs` (each tag's picture), `runner/src/trails.rs` (the file the layer reads), `runner/src/overlay/mod.rs` (`Which::Tags`: its look), `capture/src/trails.rs` (reading tags), `capture/src/trails/draw.rs` (drawing them), `capture/shaders/tag.wgsl`; the app: `app/src/overlays.rs`, `app/ui/settings.slint` (OVERLAYS), `app/ui/overlay_page.slint`.

## The job file
```json
"overlays": {"tags": {"style": "runner", "size": 0.5, "background": "pill"}},
"replays": [{"file": "a.replay", "name": "Run 2763 · shift"}, "b.replay"]
```
- `overlays.tags`: an overlay like speed or keys, the same fields (`runner.md`) but no place: `style` `white` (its `color`) or `runner` (each runner's colour), `font`, `size` (0.5 default), `color`, `background` (`pill` default), `darkness` (0.55), `outline`, `opacity`; `x`/`y` are ignored. Races only; one replay draws none.
- A runner's `name` in `replays` (up to 64 characters); without one, the file's name.

## How it works
- The runner draws each tag once at the video's size (the overlays' text, `overlay/text.rs`, the whole overlay's opacity taken in) and writes it after that runner's points in `<out>.trails.txt`: `tag w h dz` (dz: from the points up to the tag's bottom edge, 84 units over the feet) and `px` with its premultiplied pixels in hex. Without trails the file still comes (look flag 8: no lines), its points covering the clip.
- The layer keeps the texels (premultiplied linear) in the trails' buffer and, for every blended game frame, puts each tag pixel for pixel on screen, its bottom edge centred over where the runner is at that moment (between two ticks), laid over the trails (not joined by MAX), hidden where the game's depth is nearer than the head (softly over 8 units). A tag within 64 units of the camera is left out: the player's own view of that runner.
- A runner's points before their start are in the file for the tag (a runner standing in the zone has one) but no line is drawn through them (`trails.md`).

## In the app
- OVERLAYS, under Gap (races and My defaults): **Name tags**, a switch and **Edit ›**: Style (White, Their colour), font, size, colour, opacity, outline, background, darkness; no position. Field bit 39. The names are the race rows' (`replays` with `name`). The preview shows stand-ins ahead down its corridor (`stage.slint` `TagFrame`, `overlays.rs` `tag_stand_ins`): the selected race's runners but the followed one, at most three (My defaults: "Runner 2", "Runner 3"), in the tags' look at their size in the video; a click opens the page. The live viewfinder draws them as they render, with the trails (`trails.md`).
- Test step: `set tags`.

## Checked (2026-11-29, `out/race-help/tags.mkv`)
- bhop_fury, a race of 3 with SourceJump's zone, a chase 260 units back, 2 s of trails: each name over its runner in their colour on a dark pill, the followed one's too; the two others' tags over the block hiding their bodies; before the start no trail, from the zone exit on each runner's own.
