# 0001 Capture through a Vulkan layer
**Status:** accepted   **Date:** 2026-11-11
**Context:** CS:S draws through DXVK (Vulkan) on Linux and with `-vulkan` on Windows. SVR hooks about a dozen engine functions found by byte patterns and reads frames back on the CPU.
**Decision:** A Vulkan layer (`VK_LAYER_SRL_capture`) loaded for the game's process only: converts each present to NV12 on the GPU and pipes it to ffmpeg, three frames in flight.
**Rejected:** SVR-style engine hooking: fragile across game updates (we keep one update-sensitive spot, the readback slots). Screen capture (OBS-like): not frame-exact, no blur.
**Revisit if:** the game drops Vulkan, or a Vulkan Video encoder inside the layer becomes worth it.
