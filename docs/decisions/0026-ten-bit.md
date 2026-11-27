# 0026 10-bit video as an option, 8-bit the default
**Status:** accepted   **Date:** 2026-11-22
**Context:** Motion blur adds 16 frames in floating point, so the picture holds finer steps than 8 bits; rounding to 8 bits bands smooth skies, fog and haze.
**Decision:** `bit_depth` 10 (app: Output → Colours): the layer sends P010, the runner an HEVC encoder that takes 10 bits, overlays mixed at 10 bits; the editor's 10-bit export draws in 16-bit values from decode to encoder. Hyperion's sky, 15 s, 4x MSAA: 55 against 215 distinct levels in a sky patch, fog (haze 1.5) 12 against 36; files 5-12% smaller; recording 60.6 against 67 video fps (whole job +2%), with overlays 42 against 51 (+5%). Editor export 1080p: 1.7× the time plain, 2× with a grade and a Look.
**Rejected:** 10-bit by default (H.264 can't, some editors and old players can't read it); dithering to 8 bits (hides bands as noise, which the encoder then spends bits on); P010 written 4 pixels per GPU thread (half-filled writes to the readback memory: 16 fps).
**Revisit if:** it should be on by default, or a delivery format needs H.264 10-bit (libx264 can).
