# 0009 Job files in JSON
**Status:** accepted   **Date:** 2026-11-12
**Context:** The runner needs a file listing what to render; the app writes it and reads progress.
**Decision:** JSON throughout (job file, results, `--json` events): every language reads and writes it with what it has built in. `_` keys hold notes.
**Rejected:** TOML: nicer by hand, but Python can only read it without a library; hand-written files are one short job anyway.
**Revisit if:** people start writing long job files by hand.
