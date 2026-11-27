# 0003 Skip the frames outside the shutter
**Status:** accepted   **Date:** 2026-11-11
**Context:** With N game frames per video frame and K blended, the N - K outside the shutter were drawn and thrown away (SVR does the same).
**Decision:** Cover them with one long game frame (the clock sets `host_framerate` for it through srl_tickrate). A video frame becomes K + 1 game frames: 1.9-2.2x faster at exposure 0.25.
**Rejected:** `mat_norendering` for those frames: drawing was only 19% of a frame, the engine's tick work remains.
**Revisit if:** a game where one long frame changes the simulation (here it matches by the match standard).
