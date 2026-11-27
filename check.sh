#!/bin/sh
# The one check: formatting, lints (warnings are errors), tests, the Windows type-check, Python syntax (measure/ when present, branding/),
# the C of the clock and fast files, the doc budgets and the privacy scan. Nothing is done until this passes.
set -eu
cd "$(dirname "$0")"
cargo fmt --all -- --check
cargo clippy --release --all-targets --quiet -- -D warnings
cargo test --release --quiet
# The same code for Windows, type-checked only (docs/windows.md), when the target is
# installed. Without MinGW, gcc stands in for ring's C (HTTPS): never linked here.
if rustup target list --installed 2>/dev/null | grep -qx x86_64-pc-windows-gnu; then
    command -v x86_64-w64-mingw32-gcc > /dev/null || export CC_x86_64_pc_windows_gnu=gcc AR_x86_64_pc_windows_gnu=ar
    cargo clippy --target x86_64-pc-windows-gnu --workspace --all-targets --quiet -- -D warnings
else
    echo "check: Windows skipped (rustup target add x86_64-pc-windows-gnu)"
fi
for d in measure capture/test-app branding; do if [ -d "$d" ]; then python3 -m compileall -q "$d" > /dev/null; fi; done
gcc -fsyntax-only -Wall -Werror clock/srl_clock.c
gcc -fsyntax-only -Wall -Wextra -Werror fastfiles/srl_fastfiles.c fastfiles/srl_no_steam_server.c
docs/budget.sh
release/privacy-scan.sh --tree
echo "check: all passed"
