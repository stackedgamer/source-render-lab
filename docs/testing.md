# Testing renders
How to show that a change changes nothing (or what it changes), and how to measure speed.

**Key files:** `measure/` (`perf_names.py`, `hashrun.sh`, `hashcmp.sh`/`hashcmp.py`, `av_lag.py`, `start_lag.py`, `demo_lag.py`, `beep_lag.py`, `blur_compare.py`, `aa_compare.py`, `gap_compare.py`, `banding.py` (8 against 10-bit: a frame, contrast-stretched, and its distinct levels), `encode_test.py`, `bench.sh`, `pmp_report.py` + `ptracer.c`, `reproj_*.py`, `a2s_rules.py`, `probe_compare.py` (two renders' camera per frame from their probe logs, `demos.md`; `--path` by place, when the probe missed frames)), `reference/` (your own reference renders' logs, per-frame MD5s and steps; untracked), `jobs/` (job files for checks and measurements; untracked but `example.json` and `showcase.json`).

## The match standard
Camera, movement and world must match; the first-person weapon's animation may vary; audio should be right but matters less. Two renders are never bit-identical, so judge differences against run-to-run noise, with the weapon hidden (`viewmodel` off).

## Comparing two renders
- Hash mode (`hash: true`, or `SRL_RENDER_HASH=1`) writes an MD5 per raw frame before encoding and the untouched wav; `lossless` also keeps a lossless copy. `measure/hashrun.sh <label> <replay> [seconds]` renders into `out/hash/`; `measure/hashcmp.sh <a> <b>` reports identical frames, the lowest PSNR of the rest and where the audio first differs.
- Noise floor on edibles 6 s: from about 70 to 346 of 360 frames bit-identical (the same build twice can land low), the rest 69-77 dB, audio and steps identical. A different GPU/driver (Windows) gives no identical frames but 49 dB median with the same camera.
- Demos: a SourceTV demo (1,000 ticks following one player) can render as one of two variants at random; runs of the same variant are bit-identical (599-600 of 600), across variants one frame matches. Render both sides until each change's runs match a baseline variant, with `threaded_drawing` false on both: with it the lamp glows differ from frame 576 on (`decisions/0020`). Another differed every run (34 dB) and only showed speed.
- Sync: `measure/start_lag.py <video> <fps>` (a replay's picture: the first frame the bot moves out of its hold, in a render from mid-run with `movie_delay_ticks` 0, `blur_samples` 1, 240 fps; expected 25-29 ms); `measure/av_lag.py <replay> <video> <wav>` (footsteps by their onsets; its picture match, against the recorded turning, is too flat on bhop runs to trust); `measure/demo_lag.py` for demos. Beeps: `SRL_TEST_BEEPS=N` plays one every N video frames (Momentum; `beep_lag.py <wav> N`) or N demo ticks (`beep_lag.py <wav> N <tickrate>`) and says how late each is. Expected with the defaults: picture within a few ms, steps 10-15 ms behind.
- The app: test-script snapshots compared pixel for pixel (see `app.md`).

## Measuring speed
- Only on a quiet machine (check `uptime`) with the game window left alone; background load once halved the numbers, and a covered window can be throttled.
- The capture layer logs its own recording speed (`done: N frames in S s`) and the card's time per video frame by step (blending, effects, the picture, the copy out; `stage_time.rs`); `SRL_CLOCK_TIMING=1` splits a game frame's time (the game's work against Present), also as a line every 60 video frames (Strata games are killed, so they never print the report at exit); `measure/bench.sh` plays a replay without recording.
- `perf` may be closed to normal users (`kernel.perf_event_paranoid` above 2: `sudo sysctl kernel.perf_event_paranoid=2`, until a reboot); the game's libraries carry few symbols: `measure/perf_names.py` names their functions by the profiling labels they use (record with `perf record -g -p <pid>`). Without it, gdb stack samples (`LD_PRELOAD=measure/ptracer.so`, then `measure/pmp_report.py`). The game's VProf commands exist but print nothing.

## Gotchas
- ffmpeg's `psnr`/`ssim` filters paired frames wrongly against raw references; the tools measure in numpy, pairing by order.
- Decode with `-fps_mode passthrough`: AAC priming otherwise shifts the video by a frame (23 ms).
- `ffprobe -count_frames` to check every frame is in a file.
