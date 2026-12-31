#!/bin/sh
# Builds the Windows exe on Linux. On Windows, plain `cargo build --release` works too.
export RUSTC_BOOTSTRAP=1 CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
cargo build --release --bin slipway --target x86_64-pc-windows-gnu -Zbuild-std=std,panic_abort "$@"
