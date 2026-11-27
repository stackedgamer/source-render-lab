# 0012 Smooth edges with the game's own MSAA
**Status:** accepted   **Date:** 2026-11-13
**Context:** Edges were stair-stepped. The game's Vulkan renderer does support MSAA, but only reads `ScreenMSAA` at launch and saves 0 when it quits.
**Decision:** Write `ScreenMSAA` into the video config before every launch: 4x by default (12% slower), 8x a choice (19%). Camera and world unchanged; only edges differ.
**Rejected:** Our own SMAA/FXAA pass in the layer (softer, not needed); rendering at twice the size (too slow).
**Revisit if:** Windows, where the setting lives in the registry.
