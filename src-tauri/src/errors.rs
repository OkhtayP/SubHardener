use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCategory {
    InsufficientDiskSpace,
    InvalidOrCorruptMedia,
    BitmapSubtitleUnsupported,
    SubtitleParseError,
    IncompatibleCodec,
    PermissionDenied,
    Cancelled,
    ProcessError,
}

#[derive(Debug, Clone)]
pub struct ClassifiedError {
    pub category: ErrorCategory,
    pub user_message: String,
    pub sanitized_details: String,
}

impl ClassifiedError {
    pub fn to_user_string(&self) -> String {
        if self.sanitized_details.is_empty() {
            self.user_message.clone()
        } else {
            format!(
                "{}\nجزئیات فنی: {}",
                self.user_message, self.sanitized_details
            )
        }
    }
}

/// Replaces full user paths in technical logs with `<PATH>/<filename>` so diagnostic
/// messages never expose private folder structures or usernames (cross-platform `\` and `/`).
pub fn sanitize_log_paths(raw: &str, sensitive_paths: &[&Path]) -> String {
    let mut sanitized = raw.to_string();
    for path in sensitive_paths {
        let full = path.to_string_lossy();
        if full.is_empty() {
            continue;
        }
        let file_name = full
            .rsplit(['\\', '/'])
            .find(|s| !s.is_empty())
            .unwrap_or("file");
        let replacement = format!("<PATH>/{file_name}");

        sanitized = sanitized.replace(full.as_ref(), &replacement);
        let forward = full.replace('\\', "/");
        if forward != full {
            sanitized = sanitized.replace(&forward, &replacement);
        }

        if let Some(idx) = full.rfind(['\\', '/'])
            && idx > 2
        {
            let parent_str = &full[..idx];
            sanitized = sanitized.replace(parent_str, "<PATH>");
            let parent_fwd = parent_str.replace('\\', "/");
            if parent_fwd != parent_str {
                sanitized = sanitized.replace(&parent_fwd, "<PATH>");
            }
        }
    }
    sanitized
}

pub fn classify_ffmpeg_error(stderr: &str, sensitive_paths: &[&Path]) -> ClassifiedError {
    let lower = stderr.to_ascii_lowercase();
    let tail_raw = stderr
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let sanitized_details = sanitize_log_paths(&tail_raw, sensitive_paths);

    if lower.contains("no space left on device") || lower.contains("disk full") {
        return ClassifiedError {
            category: ErrorCategory::InsufficientDiskSpace,
            user_message:
                "فضای دیسک در حین تبدیل پر شد. فضای آزاد درایو مقصد را افزایش بده و دوباره تلاش کن."
                    .to_string(),
            sanitized_details,
        };
    }

    if lower.contains("permission denied") || lower.contains("access is denied") {
        return ClassifiedError {
            category: ErrorCategory::PermissionDenied,
            user_message: "دسترسی خواندن فایل ورودی یا نوشتن در پوشه مقصد وجود ندارد.".to_string(),
            sanitized_details,
        };
    }

    if lower.contains("invalid data found when processing input")
        || lower.contains("moov atom not found")
        || lower.contains("error reading header")
        || lower.contains("could not find codec parameters")
    {
        return ClassifiedError {
            category: ErrorCategory::InvalidOrCorruptMedia,
            user_message: "فایل ویدئویی خراب، ناقص یا غیرقابل خواندن است.".to_string(),
            sanitized_details,
        };
    }

    if lower.contains("subtitles")
        && (lower.contains("invalid")
            || lower.contains("could not open")
            || lower.contains("unable to parse")
            || lower.contains("no such file"))
    {
        return ClassifiedError {
            category: ErrorCategory::SubtitleParseError,
            user_message: "فایل زیرنویس خراب یا ناسازگار است و توسط موتور libass قابل خواندن نبود."
                .to_string(),
            sanitized_details,
        };
    }

    if lower.contains("could not find tag for codec")
        || lower.contains("codec not currently supported in container")
        || lower.contains("track") && lower.contains("not supported")
    {
        return ClassifiedError {
            category: ErrorCategory::IncompatibleCodec,
            user_message: "کدک انتخاب‌شده با فرمت خروجی سازگار نیست. برای MP4 حالت تبدیل صدا به AAC یا فرمت MKV را انتخاب کن.".to_string(),
            sanitized_details,
        };
    }

    ClassifiedError {
        category: ErrorCategory::ProcessError,
        user_message: "موتور FFmpeg هنگام تبدیل با خطا متوقف شد.".to_string(),
        sanitized_details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn sanitize_log_strips_private_directories() {
        let p = PathBuf::from(r"C:\Users\AliPrivate\Videos\Secret\movie.mkv");
        let log = r"Error opening C:\Users\AliPrivate\Videos\Secret\movie.mkv in C:\Users\AliPrivate\Videos\Secret";
        let clean = sanitize_log_paths(log, &[p.as_path()]);
        assert!(
            !clean.contains("AliPrivate"),
            "leaked private path: {clean}"
        );
        assert!(clean.contains("<PATH>/movie.mkv"));
    }

    #[test]
    fn classify_detects_disk_full_and_corrupt_media() {
        let disk =
            classify_ffmpeg_error("av_interleaved_write_frame(): No space left on device", &[]);
        assert_eq!(disk.category, ErrorCategory::InsufficientDiskSpace);

        let corrupt = classify_ffmpeg_error(
            "moov atom not found\nInvalid data found when processing input",
            &[],
        );
        assert_eq!(corrupt.category, ErrorCategory::InvalidOrCorruptMedia);

        let compat = classify_ffmpeg_error("Could not find tag for codec vorbis in stream #1", &[]);
        assert_eq!(compat.category, ErrorCategory::IncompatibleCodec);
    }
}
