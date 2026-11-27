# 0006 No reprojection between real frames
**Status:** accepted   **Date:** 2026-11-12
**Context:** Idea: render fewer real frames and fill the blur by turning them to in-between camera angles.
**Decision:** Not built. Tested offline: good where the player only turns, but where the player moves fast (most of a bhop run) streaks point the wrong way and keep the ripple.
**Rejected:** Per-pixel depth reprojection: not tried. It needs the game's depth buffer, which the layer can now reach (the depth probe, `capture.md`).
**Revisited:** per-pixel, on the depth, as motion blur's gap fill (`0031`): it narrows the stepping of fewer samples but doesn't replace them.
