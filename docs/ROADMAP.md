# Roadmap

## Phase 1 — Critical safety fixes & modular backend
- [x] Create backup and rollback Git checkpoint (`baseline-0.1.0-alpha-fix1`).
- [x] Eliminate risk of deleting existing user output files on FFmpeg failure.
- [x] Implement temporary output reservation + atomic non-overwriting finalization.
- [x] Fix full FFmpeg filtergraph path escaping (Windows drives, UNC, extended paths, Persian names, spaces, brackets, commas, semicolons, equals, apostrophes) and block filtergraph injection.
- [x] Add destination free disk-space validation.
- [x] Add safe cancellation and application exit cleanup (`RunEvent::Exit`).
- [x] Generate and commit `src-tauri/Cargo.lock` and fix CI workflow (`main`/`master`, `npm ci`, `--locked`).
- [x] Modularize Rust backend (`models`, `fs_safety`, `filter`, `media`, `engine`, `commands`).

## Phase 2 — Video processing engine completion
- [x] Audio stream selection and multi-audio track preservation / TV-safe stereo downmix option.
- [x] Full MP4 and MKV output selection with CRF, Preset, and H.264 compatibility profiles.
- [x] Legacy TV compatibility tests across H.264 profiles/levels (Linux FFmpeg/FFprobe verified; physical TV & Windows x64 pending).
- [x] Handling videos without container duration, bitmap subtitle detection (PGS/VobSub/external `.idx`/`.sub`/`.sup`), and structured FFmpeg error classification.
- [ ] Stress tests for large files, long videos, and complex Windows paths.

## Phase 3 — Professional Persian rendering & verification
- [x] Real HarfBuzz / FriBidi / libass / font-provider capability detection and actionable Persian diagnostics.
- [x] Encoding detection & non-destructive temporary UTF-8 normalization (UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1256) + automatic RTL BiDi RLE/PDF wrapping for Persian SRT/VTT.
- [x] Native ASS/SSA style preservation toggle (`preserve_ass_style`) without altering ASS dialogue or override tags.
- [x] Read-only Windows & Linux Persian font discovery and portable `fonts/` (`fontsdir`) support + font bundling/licensing guide (`docs/PERSIAN_FONTS.md`).
- [x] Automated Persian corpus rendering integration tests & visual frame inspection on Linux x86_64 (Windows x64 runtime execution pending).

## Phase 4 — Real frame preview & UI redesign
- [ ] Real extracted video frame preview rendered through FFmpeg/libass to match final output faithfully.
- [ ] Full subtitle styling controls (font, size, text color, outline color/width, shadow, horizontal/vertical alignment, bottom margin).
- [ ] Complete 10-section RTL Dark UI (Dashboard, Video, Subtitle, Preview, Style, Output, Queue, History, Settings, Help/About).

## Phase 5 — Multi-file queue, history & settings
- [ ] Real multi-file queue with independent subtitle/style/output settings per job, per-job progress, pause/resume where supported, cancel, remove, and safe sequential execution.
- [ ] Persistent conversion history and application settings stored locally.

## Phase 6 — FFmpeg bundling & licensing compliance
- [ ] Bundled/sidecar FFmpeg & FFprobe discovery and integrity verification.
- [ ] Full license audit for `GPL-3.0-or-later`, FFmpeg (`libx264`, `libass`, `HarfBuzz`, `FriBidi`), Rust crates, npm packages, and fonts (`LICENSE`, `docs/FFMPEG_LICENSING.md`).

## Phase 7 — Windows x64 Installer & Portable packaging
- [ ] NSIS Windows x64 installer (Desktop & Start Menu shortcuts, full uninstaller, no console window).
- [ ] Portable Windows x64 package.
- [ ] SHA-256 release manifests.

## Phase 8 — Final Windows x64 QA & release preparation
- [ ] Complete English & Persian documentation (`README.md`, `README.fa.md`, `CHANGELOG.md`, `SECURITY.md`, `LICENSE`, `CONTRIBUTING.md`, `docs/*`).
- [ ] Real Windows x64 execution, installer/uninstaller, and TV playback validation before promoting `1.0.0-rc.1` to `1.0.0`.
