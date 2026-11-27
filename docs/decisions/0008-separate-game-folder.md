# 0008 A separate game folder, the user's content mounted
**Status:** accepted   **Date:** 2026-11-11
**Context:** Renders need their own configs, plugins and settings, and must never change the user's CS:S.
**Decision:** `css/cstrike` with its own `gameinfo.txt`: the install's content read-only, every write ours. The install's `custom/*` and `download/` are always mounted, so renders look like the user's game; our configs still win.
**Rejected:** A setting for custom content: renders should look like the player's own game.
**Revisit if:** another Source game needs a different layout.
