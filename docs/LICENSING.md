# Licensing

SubHardener is licensed under **GPL-3.0-or-later**. The full license text is in
the repository root `LICENSE` file, matching `package.json` and
`src-tauri/Cargo.toml`.

## Bundled components in the Windows installers

- **FFmpeg** — bundled under `resources/ffmpeg/` with its license text
  (`FFMPEG-LICENSE.txt`). The Lite edition ships a minimal GPL build
  (libx264, libass/HarfBuzz/FriBidi; pinned by SHA-256 in the workflow);
  the Full edition ships the complete GPL build. FFmpeg source is available
  from https://ffmpeg.org and from the respective build projects.
- **Vazirmatn font** — bundled unmodified under `resources/fonts/`
  (Regular + Bold TTF for libass, woff2 for the UI) under the
  **SIL Open Font License 1.1**; see `resources/fonts/OFL.txt`.
  Project: https://github.com/rastikerdar/vazirmatn

Building from source does not redistribute FFmpeg: provide your own build
with the libass `subtitles` filter on PATH, or stage binaries into
`src-tauri/resources/ffmpeg/` as the CI workflows do.
