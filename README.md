# SubHardener 🦆

**Burn Persian subtitles into video — properly.** A local-first Windows desktop app (Rust + Tauri 2 + TypeScript + FFmpeg/libass) that turns soft subtitles into hard subtitles any TV can play, with correct Persian shaping, right-to-left order and punctuation.

[فارسی](README.fa.md)

![SubHardener dark mode](docs/screenshot-dark.png)

## Download

Grab the latest installer from [Releases](../../releases):

| Edition | Size | What's inside |
|---|---|---|
| **Lite** (recommended) | ~25 MB | Minimal FFmpeg build with libass/HarfBuzz/FriBidi, libx264, AAC/MP3, AV1 decode |
| **Full** | ~300 MB | Complete FFmpeg build, every codec/filter, NSIS + MSI installers |

Both editions bundle FFmpeg and the Vazirmatn font — **nothing else to install**, no Python, no PATH setup, works fully offline.

> ⚠️ **SmartScreen note:** the installer is not code-signed yet, so Windows may show "Windows protected your PC". Click **More info → Run anyway**. Every release ships `SHA256SUMS.txt` so you can verify your download.

## Features

- **Persian-first**: correct letter joining, ZWNJ, mixed Persian/English lines and punctuation order — including styled ASS files.
- **Legacy encoding rescue**: auto-detects Windows-1256 (CP1256) and UTF-16 subtitles and converts them on the fly.
- **Fullscreen preview**: play the actual video full-screen with the subtitle overlaid; adjust size, bottom margin, outline, text color and background box live — what you see is what gets burned in.
- **Style controls**: font, size, outline, margin, text/background colors; or preserve the original ASS styles untouched.
- **Embedded or external** subtitles: SRT / ASS / SSA / VTT / SUB files or a track inside the video.
- **Multi-audio aware**: inspect and keep/select audio tracks; TV-compatible H.264 (`yuv420p`) + AAC MP4 profile with `+faststart`, or MKV.
- **Bundled Vazirmatn font** (OFL-1.1) for both the UI and the burned subtitles — no font hunting.
- **Dark & light mode**, one-screen RTL Persian interface, duck included. 🦆
- **Safe by default**: never overwrites your source or an existing output, cancel anytime, everything stays on your machine — no uploads, no accounts.

![Fullscreen preview](docs/screenshot-preview.png)
![Light mode](docs/screenshot-light.png)

## Install

1. Download `SubHardener_*_x64-setup-lite.exe` (or the full edition) from Releases.
2. Run it. If SmartScreen appears: **More info → Run anyway**.
3. Open SubHardener, drop a video + subtitle, preview, convert. Done.

Requires Windows 10/11 x64. WebView2 Runtime is normally already present.

## Build from source

Prerequisites: Rust stable (1.94+), Node.js LTS, MSVC C++ Build Tools + Windows SDK, and an FFmpeg build with the libass `subtitles` filter on PATH (or stage binaries into `src-tauri/resources/ffmpeg/` like the workflows do).

```powershell
npm install
npm run tauri dev     # develop
npm run tauri build   # NSIS + MSI installers in src-tauri/target/release/bundle/
```

CI (`.github/workflows/`) runs the Rust test suite on Windows + Ubuntu and builds both installer editions; pushing a `v*` tag builds Lite + Full and publishes a GitHub Release with checksums.

## Licensing

SubHardener is **GPL-3.0-or-later** (see `LICENSE`). The installers bundle FFmpeg (GPL build with libx264; license text ships in `resources/ffmpeg/`) and the Vazirmatn font under the SIL Open Font License 1.1 (`resources/fonts/OFL.txt`). Details in `docs/LICENSING.md`.

## Contributing

See `CONTRIBUTING.md`. Bug reports with a short sample video/subtitle pair are gold.
