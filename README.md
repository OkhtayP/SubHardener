<div align="center">

![SubHardener — the duck who burns Persian subtitles properly](docs/banner.gif)

# SubHardener 🦆🎬

### Persian subtitles, burned in properly. No broken letters. No reversed punctuation. No drama.

**A tiny Windows app with one job:** take your video + subtitle, burn the subtitle into the picture, and hand you a file that plays on *any* TV — with Persian shaping, ZWNJ, and right-to-left order done right.

[![Version](https://img.shields.io/badge/version-1.0.0-f5a623?style=flat-square)](#download)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078d4?style=flat-square)](#install)
[![Lite size](https://img.shields.io/badge/lite-~25%20MB-2ea44f?style=flat-square)](#download)
[![Offline](https://img.shields.io/badge/100%25-offline-6f42c1?style=flat-square)](#features)

**[فارسی 🇮🇷](README.fa.md)** · [Download](#download) · [Features](#features) · [Screenshots](#screenshots) · [Install](#install) · [Build from source](#build-from-source)

</div>

---

## 🦆 Why does this exist?

Because every Persian subtitle tool either mangles the letters, flips the punctuation to the wrong end of the sentence, needs Python + FFmpeg + a prayer, or uploads your video to some stranger's server.

SubHardener is the duck who said *quack that* and built it properly: **Rust + Tauri 2 + TypeScript + FFmpeg/libass**, fully offline, FFmpeg and the Vazirmatn font bundled inside. Install it, drop your files, done.

## ⬇️ Download

Grab the latest installer from **[Releases](../../releases)**:

| Edition | Size | What's inside | Who it's for |
|---|---|---|---|
| 🪶 **Lite** (recommended) | ~25 MB | Minimal FFmpeg: libass/HarfBuzz/FriBidi, libx264, AAC/MP3, AV1 decode | Almost everyone |
| 🐘 **Full** | 125 MB (MSI 176 MB) | Complete FFmpeg, every codec/filter, NSIS + MSI installers | Codec hoarders |

**Difference?** Lite has everything the app itself needs: Persian hardsubbing, H.264, AAC/MP3 audio and reading most videos. It lacks extra codecs like Opus/VP9 and specialist FFmpeg filters the app never uses. Full is the same app with complete FFmpeg for rare, odd files. If unsure, take Lite.

Both editions bundle FFmpeg and the Vazirmatn font — **nothing else to install**, no Python, no PATH setup, works fully offline. ✈️

> ⚠️ **SmartScreen note:** the installer is not code-signed yet, so Windows may show *"Windows protected your PC"*. Click **More info → Run anyway**. Every release ships `SHA256SUMS.txt` so you can verify your download. Honest duck, honest warning. 🦆

## ✨ Features

- 🇮🇷 **Persian-first, actually** — correct letter joining, نیم‌فاصله (ZWNJ), mixed Persian/English lines and punctuation order, including styled ASS files.
- 🕰️ **Legacy encoding rescue** — auto-detects Windows-1256 (CP1256) and UTF-16 subtitles and converts them on the fly. Your ancient subtitle file is welcome here.
- ⛶ **Fullscreen preview** — play the *actual* video full-screen with the subtitle overlaid; adjust size, bottom margin, outline, text color and background box live. What you see is what gets burned in.
- 🎨 **Style controls** — font, size, outline, margin, text/background colors… or preserve the original ASS styles untouched.
- 📂 **Embedded or external** subtitles — SRT / ASS / SSA / VTT / SUB files, or a track already inside the video.
- 🔊 **Multi-audio aware** — inspect and keep/select audio tracks; TV-compatible H.264 (`yuv420p`) + AAC MP4 profile with `+faststart`, or MKV.
- 🔤 **Bundled Vazirmatn font** (OFL-1.1) for both the UI and the burned subtitles — no font hunting.
- 🌗 **Dark & light mode**, one-screen RTL Persian interface, duck included. 🦆
- 🛡️ **Safe by default** — never overwrites your source or an existing output, cancel anytime, everything stays on your machine. No uploads, no accounts, no tracking.

## 📸 Screenshots

| 🌙 Dark mode | ☀️ Light mode |
|---|---|
| ![SubHardener dark mode](docs/screenshot-dark.png) | ![SubHardener light mode](docs/screenshot-light.png) |

<div align="center">

**⛶ Fullscreen preview — tune it live, burn it once**

![Fullscreen subtitle preview](docs/screenshot-preview.png)

</div>

## 🚀 Install

1. Download `SubHardener_*_x64-setup-lite.exe` (or the full edition) from [Releases](../../releases).
2. Run it. If SmartScreen appears: **More info → Run anyway**.
3. Open SubHardener, drop a video + subtitle, preview, convert. Done. 🍿

Requires Windows 10/11 x64. WebView2 Runtime is normally already present.

## 🛠️ Build from source

Prerequisites: Rust stable (1.94+), Node.js LTS, MSVC C++ Build Tools + Windows SDK, and an FFmpeg build with the libass `subtitles` filter on PATH (or stage binaries into `src-tauri/resources/ffmpeg/` like the workflows do).

```powershell
npm install

# develop
npm run tauri dev

# NSIS + MSI installers in src-tauri/target/release/bundle/
npm run tauri build
```

CI (`.github/workflows/`) runs the Rust test suite on Windows + Ubuntu and builds both installer editions; pushing a `v*` tag builds Lite + Full and publishes a GitHub Release with checksums.

## 📜 Licensing

SubHardener is **GPL-3.0-or-later** (see [`LICENSE`](LICENSE)). The installers bundle FFmpeg (GPL build with libx264; license text ships in `resources/ffmpeg/`) and the Vazirmatn font under the SIL Open Font License 1.1 (`resources/fonts/OFL.txt`). Details in [`docs/LICENSING.md`](docs/LICENSING.md).

## 🤝 Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md). Bug reports with a short sample video/subtitle pair are gold. 🏆

<div align="center">

*Made with stubbornness and one duck. 🦆*

</div>
