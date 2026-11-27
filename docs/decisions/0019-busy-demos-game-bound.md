# 0019 Busy demos stay as fast as the game: no engine speed patches
**Status:** accepted   **Date:** 2026-11-16
**Context:** A SourceTV demo with ~40 players (mount.dem, ze map) renders at about 7 video fps against 35-50 on bhop. The game's main thread is the limit (100% of a core, GPU ~28%); each game frame costs ~6-8 ms against ~1.3. perf with names from the game's profiling labels: `CViewRender::SetUpViews` 15% (its point-contents query moves every moved entity, so weapons in hands set up each player's bones one by one), all bone setup 18% (mostly animation blending), drawing ~17%, shadows ~9%, particles ~9%, entity simulation ~9%, the leaf system 5%, temp entities 5%. Our layer is under 0.5%.
**Decision:** No patch. Each of these was measured on mount 5 s and found not worth its risk:
- Running the client's `C_BaseAnimating::ThreadedBoneSetup` before the camera (vtable wrapper on `CViewRender::OnRenderStart`, functions found by their labels, the development-only `cl_threaded_bone_setup` set in place): frames bit-identical on culture, camera setup 0.95 to 0.09 ms, but the parallel pass took 0.8 ms itself (the model cache lock serializes it): ~2%.
- `cl_threaded_*` and `r_threaded_*` in `demo_commands`: no effect (development-only cvars aren't registered; the console ignores them).
- `mat_queue_mode 2` at launch: the game crashed when recording started (our clock's fault, since fixed: `0020`).
- Player shadows off, and no drawing in the long frame (`mat_norendering`; removed since): no change.
**Rejected:** see above; also a newer DXVK (~4% of time is DXVK copying, unmeasured).
**Revisit if:** the game gets a multi-threaded client, or a render on a busy demo has to be faster than a newer CPU makes it (single-core speed is what counts here).
