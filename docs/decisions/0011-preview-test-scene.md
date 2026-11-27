# 0011 The preview is a test scene, drawn on the graphics card
**Status:** accepted   **Date:** 2026-11-13
**Context:** The preview must show every setting truthfully without starting the game. Game footage (lego2 stills) confused people.
**Decision:** A neutral corridor the app draws in Slint's OpenGL context with the renderer's exact blur method; Preview and Play switches, Play off by default; the blur-length strip as stills of one moment.
**Rejected:** Rendered sample clips (can't show every setting); a CPU loop (about 7 s to prepare, replaced).
**Revisit if:** overlays need to be shown over real gameplay.
