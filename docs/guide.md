# How to use Source Render Lab
A walk through the app, from your first render to camera paths and the editor. For what each part does inside, see the other files in `docs/`.

## Before you start
- **Steam must be running**, with the game you're rendering installed (CS:S, Momentum Mod or TF2). The app finds the game in your Steam libraries. If it can't, the file's row says so: **Choose folder…** and pick the game's folder (for CS:S, `Counter-Strike Source` in your Steam library); the app remembers it.
- **Close the game first.** A render starts its own copy of the game, always with `-insecure`, and only one copy can run at a time.
- **Your own game stays as it is.** Renders run from the app's own game folder (`css/cstrike` for CS:S), which reads your install's maps, models and custom content but never writes to it.
- The header says **No game installed** when it finds none.

## The Render screen
Three columns: the **queue** on the left, the **preview** in the middle, and the **settings** on the right.

### 1. Add files
Drop replays (`.replay`, `.mtv`, KSF's `.rec`) or demos (`.dem`) on the window, or click **Add replays or demos**. Each becomes a row in the queue, showing its game, map and length. A row that needs a map you don't have offers to download it. Nothing downloads until you click.

**Runs from the web:** paste a SourceJump run link or ID into **Run from the web** to download that run. Type a Momentum Mod map name (or paste its link) to open the map's leaderboard; click a run to add it.

### 2. Pick the part
Select a row to see its timeline:
- **Replays and your own demos** show one line for the player, with a speed strip under it. Drag across it to render only that part.
- **SourceTV demos** show a line for every player: grey where they can be followed, coloured where they're moving. Click a name to follow that player, click their line to take the stretch where they move, or drag to take any part. A red line warns when the player isn't alive for the whole clip.

### 3. Choose settings
Settings apply to every video unless you change them for one. Changed settings get a dot and a **reset** link, and **Make these my defaults** keeps them for every new video. The **?** next to a row explains it in full.
- **Motion blur:** Smoothness (samples) and Blur length (exposure); **Soft ends** fades each streak's ends.
- **Look:** game HUD, weapon, text messages; weapon and **player model** (stock or custom models from your install); Detail; Smooth edges; Edges from blur; HDR lighting; the depth effects (ambient occlusion, depth of field, distance haze, light shafts, bounced light), each with **Edit ›** for its strength and colour; **Colour**: exposure, contrast, saturation, colour wheels and presets (Vivid, Cinematic…), the editor's, shown in the open game as you drag. **Custom** takes console commands, one per line, for anything else.
- **Overlays:** speed, keys and timer. Drag them in the preview to place them (hold Shift to keep a drag straight; they catch on the picture's edges and middle, Ctrl drags freely, Esc puts one back; Ctrl+wheel resizes, Alt+arrows nudge the one whose page is open); style them on their own pages. Under Output, choose whether they go into the video, into a separate transparent `.overlay.mov`, or both.
- **Output:** video size, frame rate, 8- or 10-bit colour, map sounds, fall damage (CS:S replays only; hard landings play the hurt sound; turn it off for the silence of bhop servers, which block fall damage), and **Save to** (the folder for the videos; `out/app` otherwise).

The **preview** shows what each setting does, without starting the game: a test scene drawn with the same blur as the render. Its **Preview** menu turns it off, pauses it, or changes how fast the scene moves.

### 4. Render
**Render** renders the selected video; **Render all** renders every ticked row (untick a row to leave it out). The row shows progress and a time estimate, which gets better as the app learns your machine's speed. **Stop** ends a render and closes the game. Your queue and settings are saved, so they're still there next time.

### Make a replay (CS:S demos)
A CS:S demo's row offers **Make a replay**: the player's run, turned into a replay file beside the demo. Replays play back smoothly, seek fast, and draw an animated player with their weapon. For SourceTV demos, pick the player and the stretch first. Converted replays are marked as converted, so record sites can refuse them.

### Old replays and KSF surf replays
Replays from older shavit versions (back to 2015), from btimes and from KSF's surf servers (`.rec`) open like any other. The oldest ones (shavit before 2019, and btimes) and KSF's don't record which map they're on: the row asks for it once, then **Make a copy** saves an up-to-date copy beside the file and uses that. Where those files lack the tickrate or when the player was on the ground, it's worked out from the run itself; a few footsteps can be missing.

## Camera paths
A camera path re-renders part of a video with your own camera work: chase and orbit shots, camera moves by hand, slow motion and freezes. Select a row and press **New camera path ›**. Each path renders into a video of its own, and the row lists them. Camera paths work in CS:S and TF2, not yet in Momentum Mod.

**The page:** a timeline of the run with two lanes.
- **Camera lane:** shots as blocks: Player's view, Chase, Orbit, Side-on, By hand. The buttons add a 2-second shot at the playhead; drag a shot or its edges to change it. Between shots the camera eases from one to the next.
- **Slow motion lane:** sections that slow the game down (5–200 %), easing in and out. Drag the dot on top to set the speed. **✦ Slow-mo orbit** adds an orbit with slow motion inside it.
- **Freeze** (bullet time): the run holds still at the playhead for a length you choose, while the camera keeps moving through it.

**The viewfinder:** **Open the game** opens the game beside the app, paused at the playhead. It shows the shots as they will render, your own camera, or the player's view. Keys work in the app and in the game window:

| Key | What it does |
|---|---|
| ← → | step (Shift: ten steps) |
| , . | one tick |
| ↑ ↓ | step size |
| Right mouse (hold) | fly: mouse looks, W A S D move, Space / C up and down, Shift faster, Alt slower, wheel zooms, Q E roll |
| R / F | level the camera / aim at the player |
| K | set a key here (the game's camera, at the playhead) |
| Space / Esc | preview in the game / stop |
| Tab | switch what the game shows |
| H | hide the key help |

A key can **ride with the player**, stay on a **tripod** (turning to follow), or stay **still**. Switch it in the column; the picture at the key stays the same.

Press **Render** on the page to render the path.

## The Edit screen
The **Edit** switch at the top opens the editor. Finished renders appear in its media list; you can also drop in other videos and sound.

- **Viewer:** drag text or a picture to move it, with the same Shift, snapping, Ctrl and Esc as the overlays; Ctrl+wheel resizes it, Alt+arrows nudge it.
- **Timeline:** add clips, drag them, trim their edges, split them (S). A video's sound is its own clip, linked to the picture.
- **Clip column:** a selected clip's place, size, speed, volume, **Colour** and **Look** (glow, vignette, grain, clarity…). Text clips (T) have their font, size, colour, box and outline.
- **Crossfades and fades:** Ctrl+T crossfades two touching clips.
- **Keyframes:** animate a clip's position, size and more over time.
- **Export range:** drag on the strip above the ruler (or I and O) to export only that part.
- **Camera path:** a clip that is a queue render has a **Camera path** row. Edit its camera without leaving the editor.
- **Export:** presets **YouTube** (H.264 .mp4), **Original** (HEVC .mkv at the render's quality) and **Size limit** (fits a file size, e.g. 10 MB). **Settings ›** for the details.
- **Projects** save by themselves; the project's name is its menu (new, open, save as).

Keys: Space play/pause, K stop, L play, J back a second, arrows a frame, Home/End, S split, T text, E effects on/off, I/O export range, Ctrl+C/X/V, Ctrl+T crossfade, Ctrl+L link/unlink, Delete, Shift+Delete ripple delete, Ctrl+Z / Ctrl+Shift+Z undo/redo, Ctrl+S save, +/- zoom, Alt+arrows nudge the selected clip (Shift: ten pixels).

## Job files and the command line
For many videos, or scripts: a job file lists videos and their settings ([jobs/example.json](../jobs/example.json); every setting: [runner.md](runner.md)).
- `srl-render jobs my-jobs.json` renders them (`--check` checks without rendering).
- `srl-render render <file> <out.mkv> [start end]` renders one file (replay seconds or demo ticks).
- `srl-edit export project.json out.mp4 youtube` exports an editor project.

Each render writes `<video>.render.log` beside the video: the first place to look when something goes wrong.

## When something goes wrong
- **"Steam isn't running":** start Steam and sign in, then render again.
- **"A game is already running":** close the game. A render needs its own copy.
- **"Can't find <game> on this PC":** click **Choose folder…** on the row and pick the game's folder (`Counter-Strike Source`, `Team Fortress 2`, …, under `steamapps/common` in your Steam library). Scripts can set `CSS_DIR` (or the game's variable) instead. A message that CS:S is an older version: Render Lab needs the current 64-bit game; in Steam, Counter-Strike Source → Properties → Betas: None.
- **A missing map:** click the download on the queue row, or put the `.bsp` in the game folder's `maps` folder.
- **A render looks wrong or the game crashes (Linux):** try it with threaded drawing off (`"threaded_drawing": false` in a job file).
- **No sound in the editor (Linux):** the app plays through ALSA (PipeWire or PulseAudio work through it).
- Still stuck: the `.render.log` beside the video says what happened, step by step.
