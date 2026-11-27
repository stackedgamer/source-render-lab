# runner
The job runner (Rust): checks and renders replays (CS:S, Momentum) and demos (CS:S, TF2) with the game. The app links it (`app/src/runner/`); `srl-render` is its command line.
- The job file, results file and events are a contract with the app and with scripts in `measure/` (`docs/runner.md`); change both sides together.
- Every wait goes through `Session::sleep` or checks `Session::stopped`, so Stop and Ctrl+C close the game promptly; the game is always closed (`Game::close`/`terminate`, then `finish`).
- Windows-only code stays in `cfg!(windows)` branches; `./check.sh` type-checks it, but it has never run on Windows (`docs/windows.md`). Check Linux after any change with a short render (`docs/testing.md`).
- Deeper context: `docs/runner.md`, `docs/replays.md`, `docs/demos.md`.
