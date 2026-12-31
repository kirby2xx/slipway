# Slipway

A clean browser for Windows. Chromium engine, Brave's open-source ad blocking, no crypto, ads or AI.

## Install
Run `Slipway-Setup.exe` from the latest release. It isn't code-signed, so SmartScreen may show a warning.

## Features
- Ads, trackers and cookie banners blocked out of the box, YouTube ads included, plus your own rules
- Third-party cookies blocked, https first, tracking redirects skipped, tracking tags removed, GPC sent
- Fingerprint protection: canvas, WebGL, audio and hardware readings change per site and per start
- Extension buttons in the toolbar
- Import from Brave: bookmarks, history, extensions, and passwords from Brave's export file
- Saved logins encrypted to your Windows account, with Windows Hello before one is shown
- Game mode, sleeping tabs and a memory limit
- Five looks, custom accent, corners, size and new tab photo
- Pop-out video, side panel, private windows

## How security updates work
The web engine is WebView2, which Windows keeps updated by itself. Slipway's own updates come from this repository's releases and are checked against GitHub's published SHA-256 before installing.

## Known limits
- Extensions don't update themselves, and some can't tell which tab you're on
- Saved cards and signed-in sessions can't be imported
- No sync between devices
- Fingerprint protection covers fewer readings than Brave's, and not background workers
- Turning shields off for one site doesn't bring back third-party cookies there; that's one setting for all sites

## Build
Linux: `./build.sh`, then `./package.sh`. Windows: `cargo build --release`. Tests: `cargo test --lib`.

Check a build on Windows: set `SLIPWAY_DATA` to an empty folder, run `Slipway.exe --selftest`, then read `slipway.log` in that folder.

## Release
Raise the version in `Cargo.toml`, commit and push. Then publish a release on GitHub with a tag such as `v0.1.1`. The workflow builds, self-tests on Windows and adds the installer to it, which takes about four minutes.
