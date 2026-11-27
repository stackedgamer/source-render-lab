# 0014 The runner moves to Rust, inside the app
**Status:** accepted   **Date:** 2026-11-13
**Context:** The runner is 1,700 lines of Python started by the app; users would need Python and numpy (footstep mixing), and it has no type checking.
**Decision:** Port it to Rust as the next slice after the reorganization: one language, strict types, one check, nothing extra to install. Until then the Python runner is kept working, not extended.
**Rejected:** Typing the Python (mypy) and keeping it: still two languages and a Python install for users.
**Revisit if:** never expected.
