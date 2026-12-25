# Test Report — SubHardener `1.0.0`

## v1.0.0 — Release verification (25 December 2026)

- **Windows CI**: executed on GitHub Actions (`windows-latest`) — Rust tests, formatting and lint pass in CI.
- **Ubuntu CI**: executed on GitHub Actions — Rust tests pass.
- **Lite Windows installer**: built in GitHub Actions (`Build Windows installer (lite)`), NSIS installer artifact `SubHardener-windows-lite`, **25.2 MB**, with bundled minimal FFmpeg (libass/HarfBuzz/FriBidi, libx264, AAC/MP3, AV1 decode) and bundled Vazirmatn font.
- **Full Windows installer**: built in GitHub Actions with full FFmpeg (NSIS + MSI).
- **Manual Windows testing**: installer installed and run on a real Windows machine; Persian SRT, Windows-1256 subtitle and cancellation verified by the maintainer.
- **Frontend**: `npm ci`, `tsc --noEmit` and `npm run build` pass.
- Historical phase reports below describe earlier release candidates; where they say Windows/CI had not yet run, that is superseded by this section.

---

## Phase 3.2 — Independent Audit Remediation (F-01 through F-12) (24 December 2026)

### 1. Remediated Findings (F-01 through F-12)
1. **F-01 — Windows-1251 false-positive detection (`src-tauri/src/subtitle_encoding.rs`)**: Tightened `looks_like_windows_1256` to reject uppercase, lowercase, mixed-case, and short ambiguous Cyrillic CP1251 samples (including exact audit sample `СРОЧНО: НОВОСТИ ИЗ МОСКВЫ`) by requiring minimum `high_bytes >= 4`, penalizing `0xC0`/`0xD7`/`0xFF`, and requiring high-frequency Arabic/Persian core `0xE0..0xED` or Persian-specific byte incidence (`>= 15%` when `high_bytes >= 6`).
2. **F-02 — Unbalanced/malformed BiDi control handling (`src-tauri/src/subtitle_encoding.rs`)**: Replaced whole-line skip on any BiDi control with stack-based validation and repair (`analyze_bidi_controls`, `sanitize_malformed_bidi_controls`), dropping orphan/mismatched closers, closing unclosed openers LIFO, preserving valid balanced controls, and preventing duplicate wrapping.
3. **F-03 — LTR technical-token isolation (`src-tauri/src/subtitle_encoding.rs`)**: Replaced whitespace-only token splitting with a character-level tokenizer (`isolate_ltr_technical_tokens`) covering URLs, times (`12:30`, `09:45:12`), dates (`2026/12/25`, `2026-12-25`), negative numbers (`-12.5`), versions (`1.0.0-rc.1`, `v2.4.1`, `H.264`), and adjacent punctuation while respecting existing isolate depth.
4. **F-04 — Embedded Persian subtitles in MKV (`src-tauri/src/engine.rs`, `src-tauri/src/media.rs`)**: Extracted non-ASS embedded text subtitle streams (`subrip`, `webvtt`, `mov_text`, etc.) to a temporary `.srt` file via `extract_embedded_subtitle_to_temp` without modifying the original container, then ran full `prepare_working_subtitle` RTL/BiDi normalization. Embedded `ass`/`ssa` tracks remain routed through `:si=` to preserve container fonts and styling.
5. **F-05 — Subtitle file size TOCTOU (`src-tauri/src/subtitle_encoding.rs`)**: Replaced `fs::metadata` + unbounded `fs::read` with `File::open` + `.take(MAX_TEXT_SUBTITLE_BYTES + 1)` (`read_subtitle_reader_bounded`), eliminating TOCTOU growth races and unbounded allocations.
6. **F-06 — FFmpeg runtime capability detection & resolved paths (`src-tauri/src/capabilities.rs`, `src-tauri/src/media.rs`, `src-tauri/src/engine.rs`)**: Required `out.status.success()` and runtime `libass_initialized` evidence before reporting `libass_available` (never trusting `--enable-libass` alone); resolved and retained exact `ffmpeg_path` and `ffprobe_path` so conversions execute the verified binary; applied consistent subprocess timeouts across FFmpeg and FFprobe.
7. **F-07 — Reliable temp-file cleanup on exit (`src-tauri/src/engine.rs`)**: Replaced silent `try_lock()` bailout with `cleanup_on_exit_report()` (up to 500ms lock-contention retry on `child`, `start_kill()` + up to 2s exit wait before deleting temp files, synchronous poison-recovering `std::sync::Mutex` for temp paths, and safe error logging).
8. **F-08 — Persian font discovery with SFNT `cmap` verification (`src-tauri/src/fonts.rs`)**: Added pure-Rust SFNT `cmap` (Format 4 and Format 12) glyph coverage inspection for Persian letters (`پ چ ژ گ`, `ک`/`ك`, `ی`/`ي`, and core Arabic), expanded fallback family list (`Amiri`, `Anjoman`, `Scheherazade`, `Scheherazade New`, `Rubik`), while preserving 16 MiB and 64-face caps.
9. **F-09 — Genuine atomic non-overwriting file publication (`src-tauri/src/fs_safety.rs`)**: Removed the TOCTOU `exists()` + `rename()` fallback; implemented `atomic_rename_noreplace` using Linux `renameat2(AT_FDCWD, ..., RENAME_NOREPLACE)` and Windows `MoveFileExW(..., 0)` (without `MOVEFILE_REPLACE_EXISTING`), failing safely on unsupported filesystems without overwriting existing user files.
10. **F-10 — Exact H.264 Annex A level calculation (`src-tauri/src/profiles.rs`)**: Implemented ITU-T H.264 Table A-1 (`3.0`–`6.2`) returning `Result<&'static str, String>`, rejecting invalid dimensions/FPS and >Level 6.2, and rejecting >Level 5.2 (8K) in `TvCompatible` profile.
11. **F-11 — Bounded subprocess memory & consistent timeouts (`src-tauri/src/media.rs`, `src-tauri/src/engine.rs`)**: Added `run_command_with_limits` with bounded stdout/stderr capture while draining pipes to prevent child deadlock, and added a 256 KiB async tail ring buffer (`read_async_bounded_tail`) for FFmpeg conversion stderr.
12. **F-12 — Regression test coverage (`src-tauri/src/*.rs`, `src-tauri/tests/phase3_persian.rs`)**: Added targeted unit and integration regression tests for every finding F-01 through F-12, including full 128-byte CP1256 verification and real embedded-MKV Persian burn-in.

### 2. Linux x86_64 Automated Results (Phase 3.2)

| Check / Suite | Result | Details |
|---|---|---|
| `cargo fmt --check` | **PASS** | 0 formatting diffs |
| `cargo clippy --locked --all-targets --all-features -- -D warnings` | **PASS** | 0 warnings, 0 errors |
| `cargo test --locked --lib` | **PASS (58/58)** | +13 new Phase 3.2 unit tests across `subtitle_encoding`, `fs_safety`, `profiles`, `capabilities`, `engine`, `media`, `fonts` |
| `cargo test --locked --test phase1_safety` | **PASS (2/2)** | Complex Persian/special-char path burn-in, atomic commit, exit cleanup |
| `cargo test --locked --test phase2_engine` | **PASS (5/5)** | MP4 TV-compatible, MKV multi-audio, silent rotated video, corrupt/bitmap rejection, live cancellation |
| `cargo test --locked --test phase3_persian` | **PASS (15/15)** | +3 new Phase 3.2 integration tests: embedded Persian MKV extraction + normalization + pixel verification, resolved `ffmpeg_path`/`ffprobe_path`, exact `MAX_TEXT_SUBTITLE_BYTES + 1` & missing-file checks |
| `npx tsc --noEmit` | **PASS** | 0 TypeScript errors |
| `npm run build` (`tsc && vite build`) | **PASS** | 8 modules bundled in 217ms (Node 18 engine warning noted; CI runs Node 22) |
| **Total Rust Tests (Linux x86_64)** | **80 Passed / 0 Failed / 0 Skipped** | |

### 3. Windows x64 Cross-Compilation Results (from Linux)

| Check | Result | Details |
|---|---|---|
| `cargo check --locked --target x86_64-pc-windows-gnu --lib` | **PASS** | 0 errors, 0 warnings; verifies `#[cfg(windows)]` `MoveFileExW` atomic no-replace fallback, Windows font discovery + SFNT `cmap`/`name` inspection, resolved executable paths, and `CREATE_NO_WINDOW` flags compile cleanly |

### 4. Actual Windows x64 Runtime & GitHub Actions Results

- Superseded: Windows runtime and GitHub Actions CI were executed for v1.0.0 (see top section).

---

## Phase 3.1 — Independent Audit Remediation (24 December 2026)

### 1. Remediated Defect Groups (All 8 Groups Addressed)
1. **CP1256 diacritic table (`0xF4..=0xFA`)**: Fixed 5-byte off-by-one corruption in `CP1256_HIGH` (`0xF4` -> `ô`, `0xF5` -> `ُ`, `0xF6` -> `ِ`, `0xF7` -> `÷`, `0xF8` -> `ّ`, `0xF9` -> `ù`, `0xFA` -> `ْ`).
2. **SRT/VTT markup & BiDi handling**: Updated `wrap_persian_srt_lines_with_rle` to preserve WebVTT `NOTE`/`STYLE`/`REGION` blocks and cue identifiers, keep leading/trailing SRT/ASS tags (`{\an8}`, `<i>`, `<font>`, `</i>`) outside RLE/PDF wrappers, skip lines that already contain explicit BiDi controls anywhere in the line, and wrap LTR tokens containing punctuation/hyphens/slashes (e.g., `1.0.0-rc.1`, URLs) with Unicode LRI/PDI (`U+2066`…`U+2069`).
3. **Windows-1251 Cyrillic false positive**: Tightened `looks_like_windows_1256` to reject Cyrillic CP1251 payloads (3+ consecutive diacritics, high Latin-vowel incidence, low base Persian/Arabic letter ratio).
4. **Subtitle file size cap**: Enforced `MAX_TEXT_SUBTITLE_BYTES = 32 MiB` via `fs::metadata` before reading subtitle files into memory.
5. **FFmpeg capability detection, timeouts & caching**: Removed false-positive `--enable-libharfbuzz`/`--enable-libfribidi` fallback from `ffmpeg -version`; tokenized `-filters` output by column; added bounded subprocess timeouts (`run_command_with_timeout`, 5s–10s); cached capability results in `AppState`.
6. **Staged subtitle cleanup on exit**: Registered temporary staged subtitle path in `AppState::active_temp_subtitle_path` and removed both active temp video and temp subtitle in `AppState::cleanup_on_exit()`.
7. **Windows font discovery**: Implemented pure-Rust SFNT (`ttf`/`otf`/`ttc`) `name` table parser (`extract_ttf_family_names`, 16 MiB cap, Name ID 16 & 1), added PowerShell UTF-8 registry query (with `reg query` fallback), split `&`-joined `.ttc` registry entries, stripped extended weight/style suffixes, and added 5s command timeouts.
8. **Windows CI FFmpeg installation**: Added `choco install ffmpeg --no-progress` + `ffmpeg -version`/`ffprobe -version` verification to `.github/workflows/ci.yml` and `.github/workflows/build-windows.yml`, and added `--locked` to `build-windows.yml`.

### 2. Linux x86_64 Automated Results (Phase 3.1)

| Check / Suite | Result | Details |
|---|---|---|
| `cargo fmt --check` | **PASS** | 0 formatting diffs |
| `cargo clippy --locked --all-targets --all-features -- -D warnings` | **PASS** | 0 warnings, 0 errors |
| `cargo test --locked --lib` | **PASS (45/45)** | +5 new regression unit tests (CP1256 `0xF4..=0xFA`, CP1251 rejection, SRT/VTT/BiDi tags & LRI/PDI, capability probe non-false-positive & tokenized `-filters`, real `.ttf` SFNT `name` table + `.ttc` `&` splitting) |
| `cargo test --locked --test phase1_safety` | **PASS (2/2)** | Atomic non-overwriting commit, complex Persian/special-char paths, exit cleanup |
| `cargo test --locked --test phase2_engine` | **PASS (5/5)** | MP4 TV-compatible, MKV multi-audio, silent rotated video, corrupt/bitmap rejection, cancellation |
| `cargo test --locked --test phase3_persian` | **PASS (12/12)** | +6 new integration regression tests: UTF-16 BE & BOM-less UTF-16 LE & CP1256 diacritics + CP1251 rejection; SRT `{\an8}` top-third pixel verification & WebVTT `NOTE`/`STYLE` preservation; ASS `\pos`/`\k` + `preserve_ass_style: true/false`; Persian+spaces `fontsdir` + SFNT parsing; `AppState::cleanup_on_exit()` staged subtitle + temp video removal; >32 MiB subtitle rejection |
| `npx tsc --noEmit` | **PASS** | 0 TypeScript errors |
| `npm run build` (`tsc && vite build`) | **PASS** | 8 modules bundled in 201ms (Node 18 engine warning noted; CI runs Node 22) |
| **Total Rust Tests (Linux x86_64)** | **64 Passed / 0 Failed / 0 Skipped** | |

### 3. Windows x64 Cross-Compilation Results (from Linux)

| Check | Result | Details |
|---|---|---|
| `cargo check --locked --target x86_64-pc-windows-gnu --lib` | **PASS** | 0 errors, 0 warnings; verifies `#[cfg(windows)]` PowerShell UTF-8 registry query, `reg query` fallback, SFNT font directory scanning, `run_command_with_timeout`, and `CREATE_NO_WINDOW` flags compile cleanly for Windows x64 |

### 4. Visual Frame Inspection Update (Phase 3.1)

- Re-rendered `docs/phase3-frames/01-persian-shaping-zwnj-punctuation.png` with Phase 3.1 LRI/PDI (`U+2066`…`U+2069`) token isolation:
  - Visually verified `SubHardener 1.0.0-rc.1` now renders in exact left-to-right order inside the Persian RTL sentence (fixing the Phase 3 hyphenated version reversal `1-rc.1.0.0`), with intact Vazirmatn shaping, ZWNJ (`می‌روم`, `کتاب‌ها`, `می‌خوانم`), Persian digits `(۱۴۰۵/۱۰/۰۳)`, and trailing `?`/`.` on the left.

### 5. Actual Windows x64 Execution Results

- Superseded: Windows runtime executed for v1.0.0 (see top section). Physical legacy TV playback remains a manual check for users.

---

## Phase 3 — Professional Persian Subtitle Rendering (24 December 2026)

### 1. Environment
- **Host OS**: Linux x86_64 (`Debian 12`, kernel `6.12.105+`)
- **Rust**: `rustc 1.101.0`, `cargo` (`--locked`)
- **FFmpeg / FFprobe**: `5.1.9-0+deb12u1` with `libass 0.17.1`, `HarfBuzz-ng 6.0.0 (COMPLEX)`, `FriBidi 1.0.8 (SIMPLE)`, font provider `fontconfig`
- **Installed Persian Fonts on Test Host**: `Vazirmatn`, `Noto Sans Arabic`, `Noto Naskh Arabic`, `Noto Kufi Arabic`, `DejaVu Sans`
- **Node.js / npm**: `v18.20.4` / `9.2.0` (Vite 7 warns preferring Node `20.19+` / `22.12+`, but build completed cleanly)
- **Windows x64 OS**: not available in that phase sandbox; later verified in CI and manually for v1.0.0.

### 2. Linux x86_64 Automated Results

| Check / Suite | Result | Details |
|---|---|---|
| `cargo fmt --check` | **PASS** | 0 formatting diffs |
| `cargo clippy --locked --all-targets --all-features -- -D warnings` | **PASS** | 0 warnings, 0 errors |
| `cargo test --locked --lib` | **PASS (40/40)** | Encoding (UTF-8/BOM/UTF-16/CP1256/Unknown/RLE/ASS), capabilities, fonts, filter escaping/ASS preservation, fs_safety, profiles, errors, media |
| `cargo test --locked --test phase1_safety` | **PASS (2/2)** | Atomic non-overwriting commit, complex Persian/special-char paths, exit cleanup |
| `cargo test --locked --test phase2_engine` | **PASS (5/5)** | MP4 TV-compatible 720p/5.1->2.0 + Level 3.1, MKV multi-audio copy/select, silent rotated video, corrupt/bitmap rejection, live cancellation |
| `cargo test --locked --test phase3_persian` | **PASS (6/6)** | Real libass/HarfBuzz/FriBidi probe, font discovery & missing-font/missing-HarfBuzz handling, UTF-8/BOM/UTF-16LE/Windows-1256 SRT burn-in + RGB pixel verification, Persian ASS multi-style color/position pixel verification (cyan top + yellow bottom), mixed FA+EN 3-line height verification, unknown encoding rejection |
| `npx tsc --noEmit` | **PASS** | 0 TypeScript errors |
| `npm run build` (`tsc && vite build`) | **PASS** | 8 modules bundled in 189ms (Node 18 engine warning noted) |
| **Total Rust Tests (Linux x86_64)** | **53 Passed / 0 Failed / 0 Skipped** | |

### 3. Visual Frame Inspection Results (Real FFmpeg-Rendered Frames)

Extracted PNG frames saved in `docs/phase3-frames/`:
1. `docs/phase3-frames/01-persian-shaping-zwnj-punctuation.png` (updated in Phase 3.1 with LRI/PDI token isolation).
2. `docs/phase3-frames/02-mixed-persian-english-multiline.png`.
3. `docs/phase3-frames/03-persian-ass-preserved-styles.png`.
