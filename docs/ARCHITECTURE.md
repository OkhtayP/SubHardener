# Architecture

## High-level design

- **Tauri 2** hosts the desktop UI and exposes a narrow, backward-compatible IPC surface.
- **TypeScript/Vite** renders the Persian RTL interface. It never constructs shell commands.
- **Rust Backend (`src-tauri/src/`)** is organized into focused modules:
  - `models.rs`: Shared IPC request/response DTOs (`#[serde(default)]` for backward compatibility).
  - `fs_safety.rs`: Non-overwriting `AtomicOutput` (unique temp reservation, hard-link/rename commit, temp-only `Drop` cleanup), path validation, and free disk-space checks (`fs4`).
  - `filter.rs`: Complete FFmpeg filtergraph path escaping (Windows drives, UNC, extended `\\?\`, Persian paths, apostrophes, brackets, commas, semicolons, equals), `fontsdir` escaping, and optional ASS/SSA native style preservation.
  - `subtitle_encoding.rs`: Encoding detection (UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1256), non-destructive temporary UTF-8 staging (`StagedSubtitle` RAII guard), automatic RTL BiDi paragraph wrapping (`U+202B`/`U+202C`) for Persian SRT/VTT working copies, and ASS/SSA metadata inspection without altering ASS dialogue or override tags.
  - `capabilities.rs`: Real FFmpeg/FFprobe/libass/HarfBuzz/FriBidi/font-provider capability inspection (combining `-version`, `-filters`, and a 1-frame verbose `libass` runtime probe) with Persian diagnostics.
  - `fonts.rs`: Read-only Windows & Linux Persian font discovery and portable `fonts/` directory detection.
  - `profiles.rs`: Four output profiles (`Standard` = CRF 20/veryfast, `TvCompatible` = CRF 21/faster, `HighQuality`, `Custom`), per-encoder argument construction (libx264/NVENC/QSV/AMF with conservative quality mapping), adaptive H.264 Annex A level calculation, MP4/MKV container-codec validation, multi-audio mapping/downmix, and output size estimation.
  - `errors.rs`: Structured FFmpeg error classification and private-path sanitization.
  - `media.rs`: FFprobe JSON analysis (including rotation, SAR/DAR, stream-level duration fallback) and bitmap subtitle detection (PGS/VobSub/IDX/SUB/SUP).
  - `encoder.rs`: Runtime hardware-encoder selection (NVENC/QSV/AMF). Candidates listed by `ffmpeg -encoders` are verified with a real 2-frame probe encode at the source resolution/profile and cached; any failure falls back to libx264. TV Compatible / High Quality profiles and >4K sources stay on CPU. The Lite FFmpeg build has no GPU encoders, so Lite always uses libx264.
  - `engine.rs`: Async FFmpeg execution, real-time progress (determinate & indeterminate, throttled, with the encoder actually in use), cancellation, and exit cleanup.
  - `commands.rs`: Tauri IPC command handlers.

## IPC commands

| Command | Purpose |
|---|---|
| `check_tools` | Detect FFmpeg and FFprobe on PATH (Phase 1/2 contract) |
| `check_persian_capabilities` | Inspect FFmpeg, `subtitles` filter, `libass`, `HarfBuzz`, `FriBidi`, and font provider |
| `discover_fonts` | Discover installed Persian-capable fonts and optional portable `fonts/` folder |
| `probe_media` | Return video, audio, and subtitle stream metadata for a selected video |
| `inspect_external_subtitle` | Detect bitmap vs. text subtitles, encoding, and ASS/SSA style metadata |
| `estimate_output_size` | Compute estimated output size range with disclaimer |
| `start_conversion` | Validate capabilities/paths/encoding, stage temp files, run FFmpeg, and commit atomically |
| `cancel_conversion` | Kill the active FFmpeg child process and clean temporary files |

The multi-file queue is frontend orchestration over `start_conversion`: each job snapshots its subtitle source, style, output and audio settings when added, jobs run strictly one at a time, and the backend busy guard, cancellation and non-overwriting output rules are unchanged.

Events:

- `conversion-progress`: percentage, indeterminate flag, out time, speed, encoder label, and state. The frontend derives a smoothed ETA from out time vs. media duration.
- `conversion-finished`: output path and terminal state (`completed` / `cancelled`).

## Persian shaping, RTL BiDi, and ASS/SSA preservation

1. **Capability gate**: Before conversion, `inspect_persian_capabilities()` verifies FFmpeg, `subtitles` filter, `libass`, `HarfBuzz`, and `FriBidi`. If `libass`, `HarfBuzz`, or `FriBidi` is confirmed absent, conversion is stopped with a clear Persian explanation instead of silently producing broken or disconnected Persian text.
2. **Encoding & RTL normalization**: Non-UTF-8 subtitles (UTF-8 BOM, UTF-16 LE/BE, Windows-1256) are transcoded to a temporary UTF-8 working copy (`StagedSubtitle`); original files are never modified. For Persian SRT/VTT working copies, dialogue lines (never cue indices or timestamps) are wrapped with Unicode RLE/PDF (`U+202B`…`U+202C`) so `libass`/`FriBidi` uses RTL base paragraph direction for trailing punctuation and mixed Persian-English sentences.
3. **ASS/SSA preservation**: When `preserve_ass_style` is enabled (default), `:force_style=...` is omitted for ASS/SSA subtitles and dialogue/override tags are left untouched, preserving native font families, sizes, primary/outline colors, outlines/shadows, alignments, positioning, margins, and multiple styles.

## Security & safety boundaries

- No shell interpolation; all arguments are passed directly to process APIs (`CREATE_NO_WINDOW` on Windows).
- Existing output files are never overwritten or deleted; failures and cancellations delete only SubHardener's own temporary files.
- Error logs sanitize user directory paths before surfacing diagnostics.
- Fully local and offline: no telemetry, cloud calls, or remote media fetches.
