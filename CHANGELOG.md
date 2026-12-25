# Changelog

## Unreleased

### Added
- Multi-file processing queue: add several videos at once (file picker or drag-and-drop), same-basename subtitle auto-matching (`.srt`/`.ass`/`.ssa`/`.vtt`, including `.fa.` variants) with per-job external subtitle override, per-job style/output/audio settings snapshot, sequential execution with per-job status and progress, cancel-current (queue continues), stop-queue, remove/retry, and clear-finished. Outputs are derived next to each source (`<name>-hardsub.<ext>`) and never overwrite existing files. A failed job does not stop the rest of the queue.
- Hardware H.264 encoding (NVENC / Quick Sync / AMF) with runtime probe and automatic libx264 fallback, plus an encoder-mode setting (Auto / GPU / CPU) that is also snapshotted per queue job. TV Compatible and High Quality profiles stay on CPU for compatibility/quality. Note: the Lite edition's minimal FFmpeg has no GPU encoders, so it keeps using libx264.
- Approximate remaining-time (ETA) display during conversion, smoothed to avoid jumping values; in the queue it resets for each job and uses that file's duration.

### Changed
- Faster default encoding presets at the same CRF quality target: Standard now uses x264 `veryfast` (was `medium`), TV Compatible uses `faster` (was `medium`), and the Custom preset default is `veryfast`.

### Fixed
- Processing speed (e.g. `1.25x`) and encoder name now render as LTR-isolated units inside the Persian RTL progress line (including per-job queue status) instead of being reordered by the BiDi algorithm.

## v1.0.0 — 2026-12-25

First public release. 🦆

### Added
- Fullscreen subtitle preview on the real video, with live size / margin / outline / text-color / background-box controls that apply to the burned output.
- Text color and background-box color options for burned subtitles.
- Bundled Vazirmatn font (OFL-1.1) for the UI and for libass rendering — no system font required.
- Light mode alongside the dark theme, with the choice remembered.
- Duck cinema logo and matching Windows app icon.
- Lite edition (~25 MB) with a minimal FFmpeg build (libass/HarfBuzz/FriBidi, libx264, AAC/MP3, AV1 decode), checksum-pinned in CI.
- Release workflow: tagging `v*` builds Lite + Full installers and publishes them with `SHA256SUMS.txt`.

### Fixed
- ASS/SSA Persian dialogue direction: mixed Persian/Latin lines and punctuation now render in the correct order, preserving override tags and styles.
- One-screen layout rewritten as a single coherent grid — no overlapping panels in either theme, empty or loaded state, at 1320×860 and 980×680.

### Notes
- Installers are not code-signed yet; Windows SmartScreen may warn on first run (More info → Run anyway). Verify downloads against `SHA256SUMS.txt`.
- Windows 10/11 x64 only for now.
