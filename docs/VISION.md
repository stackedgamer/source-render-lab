# Vision
**Pitch:** a desktop app that turns Source engine recordings into high-quality videos with real motion blur, as good as or better than SourceDemoRender (SVR), and easy enough that most people only pick a file and press Render. Built first for Counter-Strike: Source and Momentum Mod.

**Users:** players and communities who want videos of runs and gameplay: bhop and surf first, then regular gameplay, any demo. Their inputs are equal: shavit replay files, Momentum replays, a player's own demos, SourceTV demos.

**Pillars:**
- **Quality first.** SVR-style blending of real game frames in linear light. The default (64 samples at exposure 0.25, no HUD or viewmodel) is the reference to match or beat.
- **Truthful preview.** Every setting shows in the app what it will do in the video, without starting the game.
- **Repeatable.** The same file and settings give the same video; a change is judged by whether camera, movement and world still match.
- **Simple.** Sensible defaults, one queue, per-video overrides; bulk renders need only the files.
- **Everything on the user's machine,** in one app, Windows and Linux. The game is never modified, the user's own game install and settings are never touched, and the game only runs with `-insecure`.

**Non-goals:**
- Rendering on servers.
- Guessing what's worth recording. Demo reading is an overview; the user picks the moments.
- Depending on any one community or site: runs from SourceJump and Momentum Mod are a convenience; everything works offline from files.
- A general-purpose video editor: the built-in editor covers cutting, sound, titles and camera work for game videos.

**Constraints:** the game's Vulkan renderer (DXVK; `-vulkan` on Windows). One game instance at a time. Never touch a VAC-secured game.

**References:** SourceDemoRender: its blur method and settings (`sdr_sample_mult`, `sdr_sample_exposure`), what this project matches and improves on (frame skipping, GPU encoding). shavit's replay bots: how a replay is played on a bot.
