# 0021 TF2 started without its script
**Status:** accepted   **Date:** 2026-11-17
**Context:** TF2's `tf.sh` stops unless it runs inside Steam's "sniper" container (Steam Linux Runtime 3.0). CS:S's `cstrike.sh` has no such check. Inside the container the layer, `LD_PRELOAD` and our paths would all have to be passed through it.
**Decision:** On Linux the runner starts `tf_linux64` itself with the install's `bin/linux64` on `LD_LIBRARY_PATH` (what the script adds). Every library resolves on a common desktop Linux, and the step 1 render was correct. CS:S keeps its script.
**Rejected:** Running inside the sniper container: more moving parts, and nothing needed it so far.
**Revisit if:** TF2 fails to start or misbehaves on another machine (missing or too old system libraries); then the container, with the layer and the clock passed in.
