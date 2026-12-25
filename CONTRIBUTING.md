# Contributing

1. Create a focused branch for each change.
2. Keep Rust responsibilities in `src-tauri`; do not launch shell commands from the frontend.
3. Run `npm run build`, `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo test` before submitting.
4. Add tests for stream parsing, subtitle-filter construction, path edge cases and conversion lifecycle changes.
5. Do not commit video/audio files, private user paths, secrets, FFmpeg binaries or generated installer files.
6. Document Windows-only manual checks when automation is not possible.

A license has not yet been selected; contribution terms need to be finalized by the project maintainer before accepting external contributions.
