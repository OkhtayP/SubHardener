# SubHardener

A local-first Windows desktop application that burns an embedded or external subtitle track into a new video file. Built with **Rust + Tauri 2 + TypeScript + FFmpeg**.

> **Status: 1.0.0-rc.1 (release candidate).** Core logic is tested on Linux; **not yet verified on a real Windows machine**. The Windows installer built by the *Build Windows installer* workflow bundles `ffmpeg.exe`/`ffprobe.exe` (with the libass `subtitles` filter) under `resources/ffmpeg/`; building from source still requires an FFmpeg build with libass/HarfBuzz on PATH, and the workflow stages the bundled copies into `src-tauri/resources/ffmpeg/` before packaging. Do not treat this as a finished consumer release until the Windows CI and a manual Windows test pass.

## What works

- Select a local video through a native file dialog.
- Inspect streams with `ffprobe` and display video details.
- Select an embedded subtitle stream or an external SRT/ASS/SSA/VTT/SUB file.
- Burn subtitles with FFmpeg's `subtitles` filter (libass).
- Apply basic font family, size, outline and bottom-margin overrides.
- Encode H.264 video as `yuv420p` and AAC audio; MP4 gets `+faststart`.
- Show conversion progress and allow the running FFmpeg process to be cancelled.
- Protect the input by writing to a new output path and refusing to overwrite an existing destination.
- Keep media processing local; there is no cloud upload or account connection.

## Not implemented yet

- Real frame preview / seekable video preview.
- Multi-file conversion queue.
- Full custom output profiles and quality controls.
- Hardware encoding, font discovery and font installation.
- Subtitle delay/synchronization controls.
- Automated Windows end-to-end testing against a physical TV model.
- Final product identity and theme selection. The current graphite/copper visual direction is provisional.

## Requirements (Windows 10/11 x64)

1. Rust stable via [rustup](https://rustup.rs/). Tauri 2 requires a supported Rust toolchain; this project is configured for Rust 1.94 or newer. As of 17 December 2026, Rust stable is 1.100.1.
2. Node.js LTS and npm.
3. Microsoft C++ Build Tools with the MSVC toolchain and Windows SDK.
4. WebView2 Runtime (normally present on current Windows 10/11 systems).
5. FFmpeg and FFprobe available on `PATH`. The FFmpeg build must include the `subtitles` filter and libass. For complex Persian shaping, use a libass build with HarfBuzz support; the app relies on libass automatic shaping because older FFmpeg builds may not expose an explicit `shaping` filter option.

Official Windows/Tauri prerequisites: https://v2.tauri.app/start/prerequisites/

## Run locally

Open PowerShell in the repository root:

```powershell
npm install
npm run tauri dev
```

The first Rust build may take several minutes while Cargo compiles dependencies.

## Build Windows installers

```powershell
npm install
npm run tauri build
```

Artifacts are written under `src-tauri/target/release/bundle/` (NSIS and MSI, depending on the installed toolchain and bundler support).

## Verify the media tools

```powershell
ffmpeg -version
ffprobe -version
ffmpeg -hide_banner -filters | findstr subtitles
```

If the `subtitles` filter is missing, install an FFmpeg build compiled with libass. This project intentionally does not download executable binaries on its own.

## Safety and file handling

- FFmpeg is launched with an argument vector, not through a shell command string.
- Input and external subtitle paths are checked before processing.
- Output paths must use MP4/M4V/MKV extensions, point to an existing directory, and must not already exist.
- The source file is never used as the output path.
- FFmpeg's `-n` flag prevents accidental overwrite.
- Tauri capabilities are limited to the native open/save dialogs and core defaults.

This is not a security sandbox for arbitrary third-party media decoders. Treat untrusted media files with normal caution and keep FFmpeg updated.

## Licensing

SubHardener is licensed under **GPL-3.0-or-later** (see `LICENSE`). The Windows installer bundles FFmpeg (see `resources/ffmpeg/FFMPEG-LICENSE.txt` in the install folder); its licensing depends on the exact build the workflow packages. See `docs/LICENSING.md`.

## Project structure

```text
src/                         TypeScript UI
src-tauri/src/lib.rs          Rust commands, probing and FFmpeg process control
src-tauri/capabilities/       Tauri v2 permissions
src-tauri/tauri.conf.json     Desktop application configuration
docs/                         Architecture, security, roadmap and licensing notes
.github/workflows/            Windows CI workflow
```

## Current limitations to know about

The app leaves libass shaping at its default automatic mode for compatibility with FFmpeg builds that do not expose an explicit `shaping` filter option. Correct complex Arabic-script shaping still depends on the FFmpeg/libass build having HarfBuzz support. Font rendering also depends on fonts installed on the Windows machine. Always inspect the generated file before relying on it for a TV playback session.

The default H.264/AAC MP4 profile is broadly compatible, but no universal compatibility guarantee can be made without the exact television model and firmware.

## Contributing

See `CONTRIBUTING.md`. Keep changes small, testable and documented. Never commit personal media, private paths, API keys or generated installers unless explicitly intended.
