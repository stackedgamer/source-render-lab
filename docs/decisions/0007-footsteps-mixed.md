# 0007 Footsteps mixed in afterwards
**Status:** accepted   **Date:** 2026-11-12
**Context:** The replay bot moves in noclip, which makes no footsteps; played by the engine, steps spread by up to about 50 ms.
**Decision:** The plugin works steps out like the game's movement code (surface, sample, seeded pick), writes them to a file, and the runner (`runner/src/replay/steps/`) adds them to the engine's audio at their exact ticks.
**Rejected:** Hooking the engine's footstep code like shavit (needs DHooks); playing them in game (`steps_in_game`, kept for comparison).
**Revisit if:** a map's room effect (DSP) audibly changes steps; then apply it to the mix.
