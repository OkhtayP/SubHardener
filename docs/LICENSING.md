# Licensing

SubHardener is licensed under **GPL-3.0-or-later**. The full license text is in
the repository root `LICENSE` file, matching `package.json` and
`src-tauri/Cargo.toml`.

## Bundled components in the Windows installers

- **FFmpeg** — bundled under `resources/ffmpeg/` together with its license text
  (`FFMPEG-LICENSE.txt` and any additional third-party license files from the
  upstream build). The Lite edition ships a minimal GPL build
  (libx264, libass/HarfBuzz/FriBidi, AAC; pinned by SHA-256 in the workflow);
  the Full edition ships the complete GPL build.
- **Vazirmatn font** — bundled unmodified under `resources/fonts/`
  (Regular + Bold TTF for libass, woff2 for the UI) under the
  **SIL Open Font License 1.1**; see `resources/fonts/OFL.txt`.
  Project: https://github.com/rastikerdar/vazirmatn

## GPL-3.0 Corresponding Source (Section 6)

Because the Windows installers redistribute GPL-licensed FFmpeg binaries
(including `libx264`), anyone distributing those binaries must ensure the
exact Corresponding Source (including build scripts/configuration) for each
bundled FFmpeg build remains available under GPL-3.0 Section 6:

- **SubHardener source**: tagged in this Git repository matching each release.
- **Lite FFmpeg build**: fetched from `aidevs-pt/ffmpeg-builds` (tag `v9.1-1`,
  SHA-256 pinned in `.github/workflows/release.yml`). Release maintainers
  should mirror the exact upstream FFmpeg and dependency source tarballs (or
  the upstream build scripts + source archive) alongside the GitHub Release so
  availability does not depend on a third-party repository staying online.
- **Full FFmpeg build**: installed from the `ffmpeg-full` Chocolatey package
  (Gyan.dev GPL build). Release maintainers should record the exact package
  version and mirror or link the corresponding source archive per GPL-3.0 §6.

Building from source does not redistribute FFmpeg: provide your own build
with the libass `subtitles` filter on PATH, or stage binaries into
`src-tauri/resources/ffmpeg/` as the CI workflows do.
