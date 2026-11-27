# 0024 The game's detail: Maximum by default, Fast as the choice
**Status:** accepted   **Date:** 2026-11-21
**Context:** Job files rendered with the game's normal settings (no texture filtering, blob shadows, no MSAA) and the app with "Best game quality". Each detail setting was tested on its own from the same frame (`game-folder.md`).
**Decision:** One `detail` setting replaces `best_quality`: `maximum` (default everywhere, job files included, with 4x MSAA) and `fast`, the same with round blob shadows, the only part that costs time (about 5%). Settings that showed no change (grass and prop distances, static prop LOD, decals) are left out. Momentum gets its highest levels in its copy of the player's `video.txt`.
**Rejected:** A third "game's normal" choice (blurry floors, nothing faster than Fast); forcing prop fade distances (the mapper's; no client setting).
**Revisit if:** a map shows grass or props popping in (then `cl_detaildist`), or Windows, where the video config is in the registry.
