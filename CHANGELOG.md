# Changelog

## Unreleased

### Added
- Multi-file processing queue: add several videos at once (file picker or drag-and-drop), same-basename subtitle auto-matching (`.srt`/`.ass`/`.ssa`/`.vtt`, including `.fa.` variants) with per-job external subtitle override, per-job style/output/audio settings snapshot, sequential execution with per-job status and progress, cancel-current (queue continues), stop-queue, remove/retry, and clear-finished. Outputs are derived next to each source (`<name>-hardsub.<ext>`) and never overwrite existing files. A failed job does not stop the rest of the queue.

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
