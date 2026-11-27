# 0005 NVENC HEVC at CQ 16, any encoder that works
**Status:** accepted   **Date:** 2026-11-12
**Context:** The old default (H.264 NVENC CQ 19) was 3 dB below what the hardware can do; the tool must not be tied to NVIDIA.
**Decision:** HEVC, p5, tune hq, AQ, lookahead, CQ 16 with `-b:v 0 -maxrate 200M` (about 2 dB above the old, 3 dB above SVR's x264 CRF 15, 47-55 Mbit/s). The runner takes the first of NVENC, AMF, Quick Sync, VAAPI, libx265 that passes a test encode. 4:2:0 kept.
**Rejected:** p7 (same quality, half speed), 10-bit as the default (now an option: `0026-ten-bit.md`), 4:4:4 (YouTube delivers 4:2:0, plays in fewer places).
**Revisit if:** AMD/Intel settings get measured, or banding shows on plain maps (then dither in the shader).
