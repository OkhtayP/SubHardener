# Security policy

## Supported versions

| Version | Supported |
|---|---|
| 1.0.x | Yes |
| < 1.0 | No |

## Reporting a vulnerability

Do not publish exploit details involving a media parser, FFmpeg invocation, or Tauri IPC in a public issue. Report security vulnerabilities privately via GitHub Security Advisories on this repository.

## Security design

- Local-first; no cloud upload or telemetry.
- No command-shell interpolation (`Command::new` with direct argument arrays).
- Strict CSP (`style-src 'self'`, no `'unsafe-inline'`) and minimal Tauri dialog permissions.
- Tauri `assetProtocol` starts with an empty scope (`[]`) and grants read access dynamically only to the specific video file selected by the user.
- User-selected paths are canonicalized and validated in Rust before passing to FFmpeg/FFprobe.
- Existing output files are never overwritten (`create_new` atomic reservation).
- FFmpeg and FFprobe should be kept updated.

The application does not sandbox FFmpeg itself. Do not assume untrusted media is safe to decode.
