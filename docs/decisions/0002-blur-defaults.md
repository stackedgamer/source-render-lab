# 0002 Blur defaults: 64 samples at exposure 0.25
**Status:** accepted   **Date:** 2026-11-12
**Context:** The quality reference is a common SVR config (`sdr_sample_mult 64`, `sdr_sample_exposure 0.25`, HUD and viewmodel hidden).
**Decision:** Those are the defaults: 16 game frames blended per 60 fps video frame, in linear light. Settings stay adjustable, never hardcoded.
**Rejected:** 32 blended (128 samples): very close to 16 by eye (a faint grain in the streaks at the fastest turns, zoomed in) for a third of the speed. 8 blended: visibly stepped.
**Revisit if:** a much faster machine makes 128 cheap, or grain shows in real videos.
