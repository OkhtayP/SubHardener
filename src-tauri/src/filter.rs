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
        filter.push_str(":charenc=UTF-8");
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
        filter.push_str(&format!(
            ":force_style='FontName={font_name},FontSize={font_size},PrimaryColour=&H00FFFFFF,OutlineColour=&H00000000,BorderStyle=1,Outline={outline},Shadow={shadow},Alignment={alignment},MarginV={bottom_margin}'"
        ));
    }

    Ok(filter)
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
