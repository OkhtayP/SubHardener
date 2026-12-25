# Persian Font Discovery & Portable Bundling Guide

## 1. Runtime Font Discovery (Read-Only)

SubHardener discovers available Persian-capable fonts without ever modifying or installing system fonts:

- **Windows**: Reads `%WINDIR%\Fonts`, `%LOCALAPPDATA%\Microsoft\Windows\Fonts`, and read-only font display-name registry keys (`HKLM\...\Fonts`, `HKCU\...\Fonts`) to resolve exact DirectWrite family names (`Vazirmatn`, `Tahoma`, `Segoe UI`, `Arial`, etc.).
- **Linux**: Queries Fontconfig (`fc-list :lang=fa --format=%{family}\n`) with a filesystem fallback scan.
- **Portable folder**: Checks `<exe_dir>/fonts` and `<exe_dir>/resources/fonts` for `.ttf`/`.otf`/`.ttc` files and passes the directory to `libass` via `fontsdir='...'` (safely escaped for Persian characters and spaces).
- **No hardcoded missing fonts**: Default selection picks the highest-priority installed Persian-capable font (`Vazirmatn` > `Vazir` > `Tahoma` > `Noto Sans Arabic` > `Noto Naskh Arabic` > `Segoe UI` > `DejaVu Sans` > `Arial`). If none is found, a clear Persian warning is shown.

## 2. Portable Font Bundling & Licensing

SubHardener is licensed under **GPL-3.0-or-later**. When bundling fonts for portable or installer distributions, fonts must be shipped as separate data files inside `fonts/` alongside their own license text and must NOT use proprietary system fonts.

| Font Family | License | Safe to Bundle? | Notes |
|---|---|---|---|
| **Vazirmatn** | SIL Open Font License 1.1 (OFL-1.1) | **Yes (Recommended)** | Purpose-built for Persian typography, crisp legibility on TVs, full Persian glyph & ZWNJ coverage. Include `OFL.txt` and preserve Reserved Font Name rules when unmodified. |
| **Noto Sans Arabic / Noto Naskh Arabic** | SIL Open Font License 1.1 (OFL-1.1) | **Yes** | Broad Arabic/Persian Unicode coverage. Include `OFL.txt`. |
| **DejaVu Sans** | Bitstream Vera / DejaVu License (Permissive) | **Yes** | Good fallback; less refined Persian aesthetics than Vazirmatn. |
| **Tahoma / Segoe UI / Arial** | Microsoft Proprietary | **NO — Never Bundle** | Must only be used when already installed on the user's Windows OS. |

### Recommended Portable Packaging Strategy (Phase 6/7)
1. Bundle unmodified **Vazirmatn** (`Vazirmatn-Regular.ttf`, `Vazirmatn-Bold.ttf`) plus `fonts/OFL.txt` inside the application's `fonts/` directory.
2. SubHardener automatically detects `<exe_dir>/fonts` and passes `:fontsdir='...'` to FFmpeg's `subtitles` filter, so Persian rendering works out of the box even on stripped Windows installations without installing anything into `%WINDIR%\Fonts`.
