# 0010 Slint for the desktop app
**Status:** accepted   **Date:** 2026-11-13
**Context:** A Rust desktop app for Windows and Linux that must stay smooth and draw video frames straight into the window (the editor later).
**Decision:** Slint: GPU drawing, markup files for the look (easy to polish), our own widgets. Fontconfig loaded at run time, so building needs no system packages.
**Rejected:** egui (immediate mode, harder to make look polished), a web view (heavier, two languages).
**Revisit if:** the editor needs something Slint can't draw efficiently.
