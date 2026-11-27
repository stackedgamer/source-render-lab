# 0004 A game-time clock for repeatable renders
**Status:** accepted   **Date:** 2026-11-11
**Context:** Two renders of the same clip differed in 346 of 360 frames: the engine's clock follows real time, so timing depended on machine speed.
**Decision:** `srl_clock` replaces tier0's `Plat_*Time` and steps exactly one frame per game frame from a fixed 4096 s; recording and playback start on fixed ticks.
**Rejected:** `host_framerate` alone: the engine still reads real time in places.
**Revisit if:** never; renders that can't be compared can't be improved safely.
