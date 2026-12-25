# Security policy

## Supported versions

Only the latest development branch is currently maintained. This is an early alpha, not a production-supported release.

## Reporting a vulnerability

Do not publish exploit details involving a media parser, FFmpeg invocation or Tauri IPC in a public issue. Contact the repository maintainer privately once a security contact has been configured.

## Security design

- Local-first; no cloud upload.
- No command-shell interpolation.
- Minimal Tauri dialog permissions.
- User-selected paths are validated in Rust.
- Existing output files are not overwritten.
- FFmpeg and FFprobe should be kept updated.

The application does not sandbox FFmpeg itself. Do not assume untrusted media is safe to decode.
