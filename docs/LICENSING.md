# Licensing

SubHardener is licensed under **GPL-3.0-or-later**. The full license text is in
the repository root `LICENSE` file, matching `package.json` and
`src-tauri/Cargo.toml`.

FFmpeg is a separate project and is **not bundled** with SubHardener. Its
licensing depends on the precise FFmpeg build configuration, including whether
GPL components such as `libx264` are enabled and whether nonfree components are
present. Do not bundle an arbitrary FFmpeg executable in this repository. For a
distributable product that bundles FFmpeg:

1. Select an FFmpeg build and configuration with libass/HarfBuzz.
2. Review the license notices and source-offer obligations for that exact build.
3. Review the licenses of Tauri, Rust crates, frontend packages, fonts and icons.
4. Include notices and required source/build materials in the release.

Until that review is complete, the app expects the user to install FFmpeg
separately and does not redistribute FFmpeg binaries.
