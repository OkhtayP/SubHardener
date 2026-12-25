use crate::fs_safety::validate_path_safety;
use crate::models::{SubtitleSource, SubtitleStyle};
use std::path::{Path, PathBuf};

pub fn build_subtitle_filter(
    input: &Path,
    source: &SubtitleSource,
    style: &SubtitleStyle,
) -> Result<String, String> {
    let is_ass = match source {
        SubtitleSource::External { subtitle_path } => Path::new(subtitle_path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ass" | "ssa")),
        SubtitleSource::Embedded { .. } => false,
    };
    build_subtitle_filter_with_options(input, source, style, is_ass)
}

pub fn build_subtitle_filter_with_options(
    input: &Path,
    source: &SubtitleSource,
    style: &SubtitleStyle,
    is_ass_or_ssa: bool,
) -> Result<String, String> {
    let (subtitle_path, subtitle_index) = match source {
        SubtitleSource::Embedded { subtitle_index } => {
            validate_path_safety(input, "ویدئو")?;
            (input.to_path_buf(), Some(*subtitle_index))
        }
        SubtitleSource::External { subtitle_path } => {
            let path = PathBuf::from(subtitle_path);
            validate_path_safety(&path, "زیرنویس خارجی")?;
            if !path.is_file() {
                return Err("فایل زیرنویس خارجی پیدا نشد.".to_string());
            }
            (path, None)
        }
    };

    let escaped_path = escape_filter_path(&subtitle_path)?;
    let mut filter = format!("subtitles=filename='{escaped_path}'");

    if let Some(index) = subtitle_index {
        filter.push_str(&format!(":si={index}"));
    } else {
        filter.push_str("");
    }

    if let Some(ref raw_fonts_dir) = style.fonts_dir
        && !raw_fonts_dir.trim().is_empty()
    {
        let fonts_path = PathBuf::from(raw_fonts_dir.trim());
        validate_path_safety(&fonts_path, "پوشه فونت")?;
        if fonts_path.is_dir() {
            let escaped_fonts_dir = escape_filter_path(&fonts_path)?;
            filter.push_str(&format!(":fontsdir='{escaped_fonts_dir}'"));
        }
    }

    // Preserve native ASS/SSA styles (fonts, colors, positions, multiple styles, dialogue overrides)
    // whenever the subtitle is ASS/SSA and preserve_ass_style is enabled.
    let preserve_native = is_ass_or_ssa && style.preserve_ass_style;
    if !preserve_native {
        let font_size = style.font_size.clamp(12, 72);
        let outline = style.outline.clamp(0, 8);
        let shadow = style.shadow.unwrap_or(1).clamp(0, 4);
        let alignment = style.alignment.unwrap_or(2).clamp(1, 9);
        let bottom_margin = style.bottom_margin.clamp(0, 200);
        let font_name = sanitize_font_name(&style.font_name);
        let primary =
            hex_to_ass_colour(style.text_color.as_deref()).unwrap_or_else(|| "&H00FFFFFF".into());
        // In libass/ASS, BorderStyle=3 (opaque box) uses OutlineColour for the box fill
        // and BackColour for the drop-shadow behind the box.
        let (border_style, outline_colour, back_colour, effective_outline, effective_shadow) =
            match hex_to_ass_colour(style.background_color.as_deref()) {
                Some(c) => (
                    3,
                    c,
                    ",BackColour=&H00000000".to_string(),
                    outline.max(2),
                    0,
                ),
                None => (1, "&H00000000".to_string(), String::new(), outline, shadow),
            };
        filter.push_str(&format!(
            ":force_style='FontName={font_name},FontSize={font_size},PrimaryColour={primary},OutlineColour={outline_colour},BorderStyle={border_style}{back_colour},Outline={effective_outline},Shadow={effective_shadow},Alignment={alignment},MarginV={bottom_margin}'"
        ));
    }

    Ok(filter)
}

/// Strict #RRGGBB -> ASS &H00BBGGRR. Invalid input returns None (caller falls back).
pub fn hex_to_ass_colour(value: Option<&str>) -> Option<String> {
    let v = value?.trim();
    let hex = v.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let (r, g, b) = (&hex[0..2], &hex[2..4], &hex[4..6]);
    Some(format!(
        "&H00{}{}{}",
        b.to_ascii_uppercase(),
        g.to_ascii_uppercase(),
        r.to_ascii_uppercase()
    ))
}

pub fn sanitize_font_name(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .take(64)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "Tahoma".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Normalizes Windows extended-length/UNC paths and escapes all FFmpeg filtergraph
/// and option-parser metacharacters so `subtitles=filename='...'` and `fontsdir='...'`
/// are immune to special characters (`:`, `'`, `[`, `]`, `,`, `;`, `=`) and filtergraph injection.
pub fn escape_filter_path(path: &Path) -> Result<String, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err("مسیر فایل زیرنویس شامل کاراکتر غیرمجاز است.".to_string());
    }

    // Normalize Windows extended-length prefixes (`\\?\UNC\...` and `\\?\C:\...`)
    // before converting backslashes to forward slashes for FFmpeg/libass.
    let normalized = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!("//{}", rest.replace('\\', "/"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.replace('\\', "/")
    } else {
        raw.replace('\\', "/")
    };

    let mut escaped = String::with_capacity(normalized.len() + 16);
    for ch in normalized.chars() {
        match ch {
            ':' | ',' | ';' | '[' | ']' | '=' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            // Escape for the option parser, then close, escape and reopen the single quote.
            '\'' => escaped.push_str("\\'\\''"),
            _ => escaped.push(ch),
        }
    }
    Ok(escaped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_name_rejects_ass_delimiters() {
        assert_eq!(sanitize_font_name("Arial,FontSize=99"), "ArialFontSize99");
        assert_eq!(sanitize_font_name("   "), "Tahoma");
        assert_eq!(sanitize_font_name("Vazirmatn"), "Vazirmatn");
    }

    #[test]
    fn filter_path_escapes_windows_drive_colon() {
        let escaped = escape_filter_path(Path::new(r"D:\Media Files\movie.mkv")).unwrap();
        assert_eq!(escaped, r"D\:/Media Files/movie.mkv");
    }

    #[test]
    fn filter_path_handles_unc_and_extended_windows_paths() {
        let unc =
            escape_filter_path(Path::new(r"\\fileserver\Movies\فیلم [1080p]\sub.srt")).unwrap();
        assert_eq!(unc, r"//fileserver/Movies/فیلم \[1080p\]/sub.srt");

        let ext = escape_filter_path(Path::new(r"\\?\D:\فیلم‌ها\Movie, Part 1; Final.mkv")).unwrap();
        assert_eq!(ext, r"D\:/فیلم‌ها/Movie\, Part 1\; Final.mkv");

        let ext_unc = escape_filter_path(Path::new(r"\\?\UNC\nas\share\sub.srt")).unwrap();
        assert_eq!(ext_unc, "//nas/share/sub.srt");
    }

    #[test]
    fn filter_path_handles_apostrophe_brackets_commas_and_injection() {
        let escaped = escape_filter_path(Path::new("Ocean's 11 [1080p], Part 2; x=1.srt")).unwrap();
        assert_eq!(escaped, r"Ocean\'\''s 11 \[1080p\]\, Part 2\; x\=1.srt");

        let injection =
            escape_filter_path(Path::new("evil':force_style='FontSize=99.srt")).unwrap();
        assert_eq!(injection, r"evil\'\''\:force_style\=\'\''FontSize\=99.srt");
    }

    #[test]
    fn filter_path_handles_persian_paths() {
        let escaped =
            escape_filter_path(Path::new(r"C:\کاربران\آرش\فیلم‌های جدید\زیرنویس فارسی.srt"))
                .unwrap();
        assert_eq!(escaped, r"C\:/کاربران/آرش/فیلم‌های جدید/زیرنویس فارسی.srt");
    }

    #[test]
    fn filter_path_rejects_newlines_and_nul() {
        assert!(escape_filter_path(Path::new("a\nb.srt")).is_err());
        assert!(escape_filter_path(Path::new("a\0b.srt")).is_err());
    }

    #[test]
    fn subtitle_style_values_are_bounded_by_builder() {
        let style = SubtitleStyle {
            font_name: "Arial".into(),
            font_size: 200,
            outline: 90,
            bottom_margin: 900,
            preserve_ass_style: true,
            alignment: Some(20),
            shadow: Some(99),
            fonts_dir: None,
            text_color: None,
            background_color: None,
        };
        let result = build_subtitle_filter(
            Path::new("movie.mkv"),
            &SubtitleSource::Embedded { subtitle_index: 0 },
            &style,
        )
        .expect("filter should be built");
        assert!(result.contains("FontSize=72"));
        assert!(result.contains("Outline=8"));
        assert!(result.contains("Shadow=4"));
        assert!(result.contains("Alignment=9"));
        assert!(result.contains("MarginV=200"));
    }

    #[test]
    fn ass_style_preservation_omits_force_style_when_enabled() {
        let style = SubtitleStyle {
            preserve_ass_style: true,
            ..SubtitleStyle::default()
        };
        let preserved = build_subtitle_filter_with_options(
            Path::new("movie.mkv"),
            &SubtitleSource::Embedded { subtitle_index: 0 },
            &style,
            true,
        )
        .unwrap();
        assert!(!preserved.contains("force_style="));

        let mut override_style = style.clone();
        override_style.preserve_ass_style = false;
        let overridden = build_subtitle_filter_with_options(
            Path::new("movie.mkv"),
            &SubtitleSource::Embedded { subtitle_index: 0 },
            &override_style,
            true,
        )
        .unwrap();
        assert!(overridden.contains("force_style="));
    }

    #[test]
    fn hex_colours_convert_and_validate_strictly() {
        assert_eq!(
            hex_to_ass_colour(Some("#FF8000")).as_deref(),
            Some("&H000080FF")
        );
        assert_eq!(
            hex_to_ass_colour(Some("#ffffff")).as_deref(),
            Some("&H00FFFFFF")
        );
        assert_eq!(hex_to_ass_colour(Some("red")), None);
        assert_eq!(hex_to_ass_colour(Some("#FFF")), None);
        assert_eq!(hex_to_ass_colour(Some("#GGGGGG")), None);
        assert_eq!(hex_to_ass_colour(Some("#FFFFFF,FontSize=99")), None);
        assert_eq!(hex_to_ass_colour(None), None);
    }

    #[test]
    fn colours_applied_to_force_style_with_box() {
        let style = SubtitleStyle {
            text_color: Some("#FFD700".into()),
            background_color: Some("#102030".into()),
            ..SubtitleStyle::default()
        };
        let f = build_subtitle_filter_with_options(
            Path::new("m.mkv"),
            &SubtitleSource::Embedded { subtitle_index: 0 },
            &style,
            false,
        )
        .unwrap();
        assert!(f.contains("PrimaryColour=&H0000D7FF"), "{f}");
        assert!(f.contains("BorderStyle=3"), "{f}");
        assert!(f.contains("OutlineColour=&H00302010"), "{f}");
        assert!(f.contains("Shadow=0"), "{f}");
        let plain = build_subtitle_filter_with_options(
            Path::new("m.mkv"),
            &SubtitleSource::Embedded { subtitle_index: 0 },
            &SubtitleStyle::default(),
            false,
        )
        .unwrap();
        assert!(
            plain.contains("BorderStyle=1")
                && plain.contains("OutlineColour=&H00000000")
                && !plain.contains("BackColour")
        );
    }

    #[test]
    fn fonts_dir_with_persian_and_spaces_is_escaped() {
        let temp_dir = std::env::temp_dir().join("subhardener فونت فارسی test");
        let _ = std::fs::create_dir_all(&temp_dir);
        let style = SubtitleStyle {
            fonts_dir: Some(temp_dir.to_string_lossy().to_string()),
            ..SubtitleStyle::default()
        };
        let filter = build_subtitle_filter_with_options(
            Path::new("movie.mkv"),
            &SubtitleSource::Embedded { subtitle_index: 0 },
            &style,
            false,
        )
        .unwrap();
        assert!(filter.contains(":fontsdir='"));
        assert!(filter.contains("فونت فارسی"));
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
