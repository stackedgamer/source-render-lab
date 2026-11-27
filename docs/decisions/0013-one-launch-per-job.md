# 0013 One game launch per render
**Status:** accepted   **Date:** 2026-11-12, tried again 2026-11-17
**Context:** Keeping the game open between renders would save 6-15 s per job.
**Decision:** One launch per job: the layer and the clock read their settings at launch and record once, and a crash in one job can't touch the next.
**Tried (2026-11-17, shelved):** a working build kept the game open for consecutive jobs with the same launch settings (per-video settings from a file, the clock back to real time between videos, the demo script holding the game for the hand-over, console variables put back from `differences`). It saved 6-10 s per job, but a second video in a kept game differed from a lone render at 43-45 dB against 69-77 dB run-to-run noise, also without blur and with identical settings and clock: some engine state from the last video, not found. Replays and demos can't share a launch at all: srl_tickrate's `-tickrate` is read once, and a demo in a game started with it differs in every frame. Also found: a demo leaves its server's settings (`sv_noclipspeed 14`) in the running game; the clock's start value (4096 or 8192 s) doesn't change a render.
**Rejected:** the above until the engine state is found.
**Revisit if:** setup time dominates real use; start from what made the second video differ.
