<picture>
  <source media="(prefers-color-scheme: dark)" srcset="branding/lockup-dark.png">
  <img src="branding/lockup-light.png" alt="Source Render Lab" width="360">
</picture>

## Source Render Lab
Turn Source engine recordings into high-quality videos, with real motion blur, in a desktop app for Windows and Linux. Built mainly for **Counter-Strike: Source** and **Momentum Mod**, and it renders other Source games too: TF2 demos today, more to come.

Pick a replay or a demo, press Render, and get a smooth video. The game plays your recording, and every video frame is blended from many real game frames, the way SourceDemoRender (SVR) does, but faster and with more control. The app also has its own video editor, so you can cut your renders together without another program.

## What it can do
**Render**
- **Inputs:** bhop/surf replays from shavit's timer (`.replay`), Momentum Mod replays (`.mtv`), KSF surf replays (`.rec`), your own demos, and SourceTV demos, where you pick which player to follow.
- **Real motion blur:** 64 samples at exposure 0.25 by default, blended in linear light. Choose more or less blur, or soft-edged streaks.
- **Fast:** game frames that fall outside the shutter are skipped, and the video is encoded on your graphics card (NVIDIA, AMD or Intel, with a software fallback).
- **Repeatable:** the game runs on its own clock, so the same file and settings always give the same video.
- **Your game, untouched:** renders run from a separate game folder. Your install, configs and settings are never changed, and the game always starts with `-insecure`.

**Look**
- The game at its best: full detail, 16x texture filtering, smooth edges (MSAA), HDR.
- Effects worked out from the game's depth: ambient occlusion, depth of field, distance haze, light shafts from the map's sun, bounced light.
- Colour grading: exposure, contrast, saturation, colour wheels and presets, shown live in the game as you change them.
- 10-bit video for skies and fog without banding.
- Show or hide the HUD, weapon and text messages. Choose the weapon and player model, including custom models from your install.

**Races:** several runs of one map in one video, lined up at the start, the others as see-through ghosts in a colour each. Name tags over their heads, a line along each runner's path, a Gap overlay, and shots that follow any runner.

**Overlays:** speed (or the gain at each jump), keys and timer, placed and styled in the preview. They're drawn into the video, or written as a separate transparent file for your own editor.

**Camera**
- Camera paths: chase and orbit shots, keyframes, slow motion and bullet time.
- Fly the camera by hand in the game window, which works as a live viewfinder.
- Turn a demo into a replay for smooth playback, fast seeking and an animated player.

**Edit:** a built-in editor with cuts, sound, titles, fades, crossfades, layers, keyframes, speed changes, colour and looks. Export presets for YouTube, for keeping the best quality, or for a file-size limit.

**Find runs:** paste a SourceJump run link or a Momentum Mod map name to download runs from the leaderboards. Missing maps are offered for download on the queue (only when you click).

**Also:** TF2 demos. DoD:S and HL2DM are prepared but untested.

## Download
Get the latest version from **[Releases](../../releases/latest)**. There's nothing to install: unpack it anywhere with some free space and run the app from the folder.
- **Windows:** download `source-render-lab-windows.zip`, unzip it, and run `srl-render-app.exe`. The app isn't signed, so the first time Windows may say "Windows protected your PC": click **More info**, then **Run anyway**.
- **Linux:** download `source-render-lab-linux.tar.xz`, unpack it (`tar -xf source-render-lab-linux.tar.xz`), and run `./srl-render-app` in the folder. It runs on desktop Linux from about 2020 on.
- **Updating:** the app says **Update available** when there's a new version. Unpack the new one, and move your `out` folder over if your videos are in it. Your settings and queue are kept.
- **Building it yourself:** [docs/building.md](docs/building.md).

## Getting started
1. Have Steam running, with the game you're rendering (CS:S, Momentum Mod or TF2) installed.
2. Start `srl-render-app`.
3. Drop a replay or demo on the window, or click **Add replays or demos**. Pick a part of it if you like, then press **Render**.
4. Videos land in `out/app` in the app's folder unless you choose another folder under Output.

The full guide, from settings to camera paths and the editor: **[docs/guide.md](docs/guide.md)**.

## Requirements
- Windows 10 or 11, or a 64-bit desktop Linux from about 2020 on (glibc 2.31 or newer).
- A graphics card with Vulkan. Games run through their Vulkan renderer (`-vulkan` on Windows).
- The game installed through Steam. VAC-secured servers are never involved: renders run offline in a local game started with `-insecure`.

## Command line
Everything the app does also works without it:
- `srl-render render <file> <out.mkv> [start end]` renders one file.
- `srl-render jobs <jobs.json>` renders a list of videos from a job file ([jobs/example.json](jobs/example.json), [docs/runner.md](docs/runner.md)).
- `srl-edit export <project.json> <out.mkv> [youtube|original|size:10]` exports an editor project.

## Updates
At start, a release build asks GitHub once for the latest release and shows **Update available** in the header when there's a newer one. Nothing about you or your machine is sent. To turn it off, set `"check": false` in `updates.json` in the app's settings folder (`%APPDATA%\srl-render\` or `~/.config/srl-render/`), or set the environment variable `SRL_NO_UPDATE_CHECK=1`.

## Community
Questions, ideas, problems and videos: the **#source-render-lab** forum on the [SourceJump Discord](https://discord.gg/YPFn26gMqY). Bugs can also go in [Issues](../../issues).

## Contributing
Building, the project's layout and how changes are checked: [CONTRIBUTING.md](CONTRIBUTING.md). How each part works: [docs/](docs/) (start with [docs/capture.md](docs/capture.md) and [docs/app.md](docs/app.md)). Why things are the way they are: [docs/decisions/](docs/decisions/).

## Licence
GPL-3.0 ([LICENSE](LICENSE)). The downloads bundle ffmpeg (our own build), Metamod:Source and SourceMod under their own licences: [THIRD-PARTY.md](THIRD-PARTY.md).

Not affiliated with Valve. Counter-Strike: Source, Team Fortress 2 and Source are Valve's; Momentum Mod is its team's.
