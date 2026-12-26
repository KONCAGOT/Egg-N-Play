#!/bin/bash
# Builds for Windows from Linux, and runs the tests in Wine. Usage: scripts/win.sh test|build|clippy <cargo arguments>
cd "$(dirname "$0")/.." || exit 1
export RUSTC_BOOTSTRAP=1 CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER="${WINE:-wine}" CARGO_TARGET_DIR=target/win
cmd=$1; shift
exec cargo "$cmd" -Zbuild-std=std,panic_abort,panic_unwind,test,proc_macro --target x86_64-pc-windows-gnu "$@"
