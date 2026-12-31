#!/bin/sh
# Puts the built exe into dist/Slipway-Setup.exe
set -e
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
EXE=${1:-target/x86_64-pc-windows-gnu/release/slipway.exe}
mkdir -p dist/app
cp "$EXE" dist/app/Slipway.exe
cp "$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/webview2-com-sys-*/x64/WebView2Loader.dll | tail -1)" dist/app/
rm -rf dist/app/lists; cp -r lists dist/app/
cd installer
makensis -V2 -DVERSION="$V" -DOUT=../dist/Slipway-Setup.exe setup.nsi
