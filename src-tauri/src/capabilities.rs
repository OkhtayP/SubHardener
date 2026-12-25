use crate::filter::escape_filter_path;
use crate::media::{
    command_version_at, resolve_executable_path, run_command_with_limits, tool_command_path,
};
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const FILTERS_TIMEOUT: Duration = Duration::from_secs(5);
const LIBASS_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersianRenderingCapabilities {
    pub ffmpeg_available: bool,
    pub ffmpeg_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_available: bool,
    pub ffprobe_path: Option<String>,
    pub ffprobe_version: Option<String>,
    pub subtitles_filter_available: bool,
    pub ass_filter_available: bool,
    pub libass_available: bool,
    pub libass_version: Option<String>,
    pub harfbuzz_available: Option<bool>,
    pub harfbuzz_version: Option<String>,
    pub fribidi_available: Option<bool>,
    pub fribidi_version: Option<String>,
    pub font_provider: Option<String>,
    pub fontconfig_in_ffmpeg_build: bool,
    /// `"confirmed"`, `"unconfirmed"`, or `"unsupported"`
    pub persian_rendering_status: String,
    pub summary_fa: String,
    pub diagnostics_fa: Vec<String>,
    pub warnings_fa: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedLibassProbe {
    pub libass_initialized: bool,
    pub libass_version: Option<String>,
    pub harfbuzz_available: Option<bool>,
    pub harfbuzz_version: Option<String>,
    pub fribidi_available: Option<bool>,
    pub fribidi_version: Option<String>,
    pub font_provider: Option<String>,
}

/// Checks whether `ffmpeg -filters` output contains an exact filter entry with `filter_name`.
pub fn has_ffmpeg_filter(filters_output: &str, filter_name: &str) -> bool {
    filters_output.lines().any(|line| {
        let mut tokens = line.split_whitespace();
        let Some(flags) = tokens.next() else {
            return false;
        };
        let is_flag_token =
            flags.len() >= 2 && flags.chars().all(|c| matches!(c, '.' | 'T' | 'S' | 'C'));
        is_flag_token && tokens.next() == Some(filter_name)
    })
}

/// Parses FFmpeg `-v verbose` stderr output emitted by libass during a 1-frame probe.
pub fn parse_libass_verbose_output(stderr: &str) -> ParsedLibassProbe {
    let mut parsed = ParsedLibassProbe::default();

    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(pos) = trimmed.find("libass source:") {
            let ver = trimmed[pos + "libass source:".len()..].trim();
            if !ver.is_empty() {
                parsed.libass_version = Some(ver.to_string());
                parsed.libass_initialized = true;
            }
        } else if trimmed.contains("libass API version:") {
            parsed.libass_initialized = true;
        } else if let Some(pos) = trimmed.find("Shaper:") {
            parsed.libass_initialized = true;
            let shaper_str = trimmed[pos + "Shaper:".len()..].trim();
            let lower = shaper_str.to_ascii_lowercase();

            if let Some(hb_idx) = lower.find("harfbuzz") {
                parsed.harfbuzz_available = Some(true);
                let after = &shaper_str[hb_idx..];
                let token = after
                    .split_whitespace()
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" ");
                parsed.harfbuzz_version = Some(token);
            } else {
                parsed.harfbuzz_available = Some(false);
            }

            if let Some(fb_idx) = lower.find("fribidi") {
                parsed.fribidi_available = Some(true);
                let after = &shaper_str[fb_idx..];
                let token = after
                    .split_whitespace()
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" ");
                parsed.fribidi_version = Some(token);
            } else {
                parsed.fribidi_available = Some(false);
            }
        } else if let Some(pos) = trimmed.find("Using font provider ") {
            let provider = trimmed[pos + "Using font provider ".len()..].trim();
            if !provider.is_empty() {
                parsed.font_provider = Some(provider.to_string());
            }
        }
    }

    parsed
}

/// Evaluates Persian rendering capability from inspected build flags, filters, and libass probe.
///
/// NOTE:
/// - `libass_available` requires actual runtime initialization evidence (`probe.libass_initialized`),
///   NOT merely `--enable-libass` in `ffmpeg -version` build flags.
/// - `harfbuzz_available` and `fribidi_available` are ONLY confirmed from the actual `libass`
///   runtime probe.
pub fn evaluate_persian_capabilities(
    ffmpeg_available: bool,
    ffmpeg_version: Option<String>,
    ffprobe_available: bool,
    ffprobe_version: Option<String>,
    build_config: &str,
    filters_output: &str,
    probe: &ParsedLibassProbe,
) -> PersianRenderingCapabilities {
    let subtitles_filter_available = has_ffmpeg_filter(filters_output, "subtitles");
    let ass_filter_available = has_ffmpeg_filter(filters_output, "ass");

    let build_has_libass = build_config.contains("--enable-libass");
    let fontconfig_in_ffmpeg_build = build_config.contains("--enable-libfontconfig");

    // Require genuine runtime execution evidence that libass initialized cleanly.
    let libass_available = ffmpeg_available && probe.libass_initialized;

    let harfbuzz_available = probe.harfbuzz_available;
    let fribidi_available = probe.fribidi_available;

    let mut diagnostics_fa = Vec::new();
    let mut warnings_fa = Vec::new();

    if !ffmpeg_available {
        diagnostics_fa.push("FFmpeg در سیستم پیدا نشد.".to_string());
    } else {
        diagnostics_fa.push("FFmpeg در دسترس است.".to_string());
    }

    if !ffprobe_available {
        warnings_fa
            .push("FFprobe پیدا نشد؛ تحلیل مشخصات ویدئو بدون FFprobe ممکن نیست.".to_string());
    }

    if ffmpeg_available && !subtitles_filter_available {
        warnings_fa.push(
            "فیلتر subtitles در این نسخه FFmpeg وجود ندارد؛ امکان چسباندن زیرنویس متنی نیست."
                .to_string(),
        );
    }

    if ffmpeg_available && !libass_available {
        if build_has_libass {
            warnings_fa.push(
                "اگرچه --enable-libass در پیکربندی بیلد دیده شد، اما تست زمان اجرا (runtime probe) برای libass ناموفق بود؛ رندر زیرنویس فارسی تأیید نشد."
                    .to_string(),
            );
        } else {
            warnings_fa.push(
                "کتابخانه libass در این بیلد FFmpeg فعال نیست؛ رندر زیرنویس فارسی ممکن نیست."
                    .to_string(),
            );
        }
    } else if let Some(ref ver) = probe.libass_version {
        diagnostics_fa.push(format!("libass فعال است ({ver})."));
    }

    match harfbuzz_available {
        Some(true) => {
            let detail = probe.harfbuzz_version.as_deref().unwrap_or("HarfBuzz");
            diagnostics_fa.push(format!(
                "HarfBuzz فعال است ({detail}) — شکل‌دهی و اتصال حروف فارسی پشتیبانی می‌شود."
            ));
        }
        Some(false) => {
            warnings_fa.push(
                "HarfBuzz در libass فعال نیست! بدون HarfBuzz حروف فارسی جداجدا و شکسته رندر می‌شوند."
                    .to_string(),
            );
        }
        None if ffmpeg_available && libass_available => {
            warnings_fa.push(
                "وضعیت HarfBuzz در libass به‌طور قطعی تأیید نشد؛ پیش از تبدیل نهایی حتماً یک خروجی کوتاه را بررسی کن."
                    .to_string(),
            );
        }
        None => {}
    }

    match fribidi_available {
        Some(true) => {
            let detail = probe.fribidi_version.as_deref().unwrap_or("FriBidi");
            diagnostics_fa.push(format!(
                "FriBidi فعال است ({detail}) — چیدمان راست‌به‌چپ (RTL/BiDi) پشتیبانی می‌شود."
            ));
        }
        Some(false) => {
            warnings_fa.push(
                "FriBidi در libass فعال نیست! بدون FriBidi ترتیب راست‌به‌چپ جملات فارسی و متن‌های ترکیبی فارسی/انگلیسی به‌هم می‌ریزد."
                    .to_string(),
            );
        }
        None if ffmpeg_available && libass_available => {
            warnings_fa.push("وضعیت FriBidi در libass به‌طور قطعی تأیید نشد.".to_string());
        }
        None => {}
    }

    if let Some(ref provider) = probe.font_provider {
        diagnostics_fa.push(format!("موتور کشف فونت libass: {provider}"));
    } else if fontconfig_in_ffmpeg_build {
        diagnostics_fa.push("Fontconfig در پیکربندی FFmpeg فعال است.".to_string());
    } else if ffmpeg_available && libass_available {
        warnings_fa.push(
            "مکانیزم کشف فونت libass شناسایی نشد؛ ممکن است انتخاب فونت فارسی با خطا مواجه شود."
                .to_string(),
        );
    }

    let (persian_rendering_status, summary_fa) = classify_persian_status(
        ffmpeg_available,
        subtitles_filter_available,
        libass_available,
        harfbuzz_available,
        fribidi_available,
    );

    PersianRenderingCapabilities {
        ffmpeg_available,
        ffmpeg_path: None,
        ffmpeg_version,
        ffprobe_available,
        ffprobe_path: None,
        ffprobe_version,
        subtitles_filter_available,
        ass_filter_available,
        libass_available,
        libass_version: probe.libass_version.clone(),
        harfbuzz_available,
        harfbuzz_version: probe.harfbuzz_version.clone(),
        fribidi_available,
        fribidi_version: probe.fribidi_version.clone(),
        font_provider: probe.font_provider.clone(),
        fontconfig_in_ffmpeg_build,
        persian_rendering_status,
        summary_fa,
        diagnostics_fa,
        warnings_fa,
    }
}

fn classify_persian_status(
    ffmpeg_available: bool,
    subtitles_filter_available: bool,
    libass_available: bool,
    harfbuzz_available: Option<bool>,
    fribidi_available: Option<bool>,
) -> (String, String) {
    if !ffmpeg_available || !subtitles_filter_available || !libass_available {
        return (
            "unsupported".to_string(),
            "پشتیبانی رندر زیرنویس فارسی در دسترس نیست (FFmpeg یا libass/subtitles ناقص است)."
                .to_string(),
        );
    }
    if harfbuzz_available == Some(false) || fribidi_available == Some(false) {
        return (
            "unsupported".to_string(),
            "موتور libass بدون HarfBuzz یا FriBidi ساخته شده است و حروف فارسی را صحیح رندر نمی‌کند."
                .to_string(),
        );
    }
    if harfbuzz_available == Some(true) && fribidi_available == Some(true) {
        return (
            "confirmed".to_string(),
            "پشتیبانی کامل رندر فارسی تأیید شد (FFmpeg + libass + HarfBuzz + FriBidi).".to_string(),
        );
    }
    (
        "unconfirmed".to_string(),
        "FFmpeg و فیلتر subtitles موجودند، اما وجود HarfBuzz/FriBidi در libass به‌طور قطعی تأیید نشد."
            .to_string(),
    )
}

fn run_libass_runtime_probe(ffmpeg_bin: &Path) -> ParsedLibassProbe {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_srt = std::env::temp_dir().join(format!(
        "subhardener-cap-probe-{}-{nanos}.srt",
        std::process::id()
    ));
    let sample = "1\n00:00:00,000 --> 00:00:01,000\nسلام دنیا\n";
    if fs::write(&temp_srt, sample).is_err() {
        return ParsedLibassProbe::default();
    }

    let filter = match escape_filter_path(&temp_srt) {
        Ok(escaped) => format!("subtitles=filename='{escaped}':charenc=UTF-8"),
        Err(_) => {
            let _ = fs::remove_file(&temp_srt);
            return ParsedLibassProbe::default();
        }
    };

    let mut cmd = tool_command_path(ffmpeg_bin);
    cmd.args([
        "-hide_banner",
        "-v",
        "verbose",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=64x64:d=0.05",
        "-vf",
        &filter,
        "-frames:v",
        "1",
        "-f",
        "null",
        "-",
    ]);

    let output = run_command_with_limits(cmd, LIBASS_PROBE_TIMEOUT, 64 * 1024, 512 * 1024);
    let _ = fs::remove_file(&temp_srt);

    match output {
        // Require a successful exit status BEFORE parsing runtime evidence.
        Ok(out) if out.status.success() => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.trim().is_empty() {
                ParsedLibassProbe::default()
            } else {
                parse_libass_verbose_output(&stderr)
            }
        }
        _ => ParsedLibassProbe::default(),
    }
}

/// Inspects the installed FFmpeg/FFprobe environment for real Persian rendering capability,
/// resolving and retaining the exact executable paths so conversion uses the tested binary.
pub fn inspect_persian_capabilities() -> PersianRenderingCapabilities {
    let ffmpeg_resolved = resolve_executable_path("ffmpeg");
    let ffprobe_resolved = resolve_executable_path("ffprobe");

    let ffmpeg_full = ffmpeg_resolved.as_deref().and_then(|bin| {
        let mut ver_cmd = tool_command_path(bin);
        ver_cmd.arg("-version");
        run_command_with_limits(ver_cmd, VERSION_TIMEOUT, 256 * 1024, 64 * 1024)
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
    });

    let ffmpeg_available = ffmpeg_full.is_some();
    let ffmpeg_version = ffmpeg_full
        .as_deref()
        .and_then(|s| s.lines().next())
        .map(|s| s.trim().to_string());
    let build_config = ffmpeg_full.as_deref().unwrap_or("");

    let ffprobe_version = ffprobe_resolved.as_deref().and_then(command_version_at);
    let ffprobe_available = ffprobe_version.is_some();

    let filters_output = match (ffmpeg_available, ffmpeg_resolved.as_deref()) {
        (true, Some(bin)) => {
            let mut filters_cmd = tool_command_path(bin);
            filters_cmd.args(["-hide_banner", "-filters"]);
            run_command_with_limits(filters_cmd, FILTERS_TIMEOUT, 1024 * 1024, 128 * 1024)
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default()
        }
        _ => String::new(),
    };

    let has_subtitles = has_ffmpeg_filter(&filters_output, "subtitles");
    let probe = match (
        ffmpeg_available && has_subtitles,
        ffmpeg_resolved.as_deref(),
    ) {
        (true, Some(bin)) => run_libass_runtime_probe(bin),
        _ => ParsedLibassProbe::default(),
    };

    let mut caps = evaluate_persian_capabilities(
        ffmpeg_available,
        ffmpeg_version,
        ffprobe_available,
        ffprobe_version,
        build_config,
        &filters_output,
        &probe,
    );
    caps.ffmpeg_path = ffmpeg_resolved.map(|p| p.to_string_lossy().to_string());
    caps.ffprobe_path = ffprobe_resolved.map(|p| p.to_string_lossy().to_string());
    caps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_libass_verbose_probe_with_harfbuzz_and_fribidi() {
        let stderr = r#"
[Parsed_subtitles_0 @ 0x1] libass API version: 0x1701000
[Parsed_subtitles_0 @ 0x1] libass source: tarball: 0.17.1
[Parsed_subtitles_0 @ 0x1] Shaper: FriBidi 1.0.8 (SIMPLE) HarfBuzz-ng 6.0.0 (COMPLEX)
[Parsed_subtitles_0 @ 0x1] Using font provider fontconfig
"#;
        let parsed = parse_libass_verbose_output(stderr);
        assert!(parsed.libass_initialized);
        assert_eq!(parsed.libass_version.as_deref(), Some("tarball: 0.17.1"));
        assert_eq!(parsed.harfbuzz_available, Some(true));
        assert_eq!(parsed.fribidi_available, Some(true));
        assert_eq!(parsed.font_provider.as_deref(), Some("fontconfig"));
    }

    #[test]
    fn detects_missing_harfbuzz_when_libass_only_has_simple_shaper() {
        let stderr = r#"
[Parsed_subtitles_0 @ 0x1] libass source: tarball: 0.17.1
[Parsed_subtitles_0 @ 0x1] Shaper: FriBidi 1.0.8 (SIMPLE)
[Parsed_subtitles_0 @ 0x1] Using font provider directwrite
"#;
        let parsed = parse_libass_verbose_output(stderr);
        assert_eq!(parsed.harfbuzz_available, Some(false));
        assert_eq!(parsed.fribidi_available, Some(true));

        let cap = evaluate_persian_capabilities(
            true,
            Some("ffmpeg 6.1".into()),
            true,
            Some("ffprobe 6.1".into()),
            "--enable-libass",
            " ... subtitles V->V Render text subtitles onto input video.\n",
            &parsed,
        );
        assert_eq!(cap.persian_rendering_status, "unsupported");
        assert!(cap.warnings_fa.iter().any(|w| w.contains("HarfBuzz")));
    }

    #[test]
    fn detects_missing_libass_and_subtitles_filter() {
        let cap = evaluate_persian_capabilities(
            true,
            Some("ffmpeg 6.1".into()),
            true,
            Some("ffprobe 6.1".into()),
            "--enable-gpl --enable-libx264",
            " ... scale V->V Scale the input video.\n",
            &ParsedLibassProbe::default(),
        );
        assert!(!cap.subtitles_filter_available);
        assert!(!cap.libass_available);
        assert_eq!(cap.persian_rendering_status, "unsupported");
        assert!(cap.warnings_fa.iter().any(|w| w.contains("libass")));
    }

    #[test]
    fn does_not_claim_libass_or_harfbuzz_available_from_build_flags_when_runtime_probe_fails() {
        // Even with --enable-libass --enable-libharfbuzz --enable-libfribidi in build flags,
        // if runtime probe failed (empty / non-zero exit / timeout), libass_available MUST be false!
        let cap = evaluate_persian_capabilities(
            true,
            Some("ffmpeg 7.0".into()),
            true,
            Some("ffprobe 7.0".into()),
            "--enable-libass --enable-libharfbuzz --enable-libfribidi",
            " ... subtitles V->V Render text subtitles.\n ... ass V->V Render ASS subtitles.\n",
            &ParsedLibassProbe::default(),
        );
        assert!(!cap.libass_available);
        assert_eq!(cap.harfbuzz_available, None);
        assert_eq!(cap.fribidi_available, None);
        assert_eq!(cap.persian_rendering_status, "unsupported");
        assert!(cap.warnings_fa.iter().any(|w| w.contains("runtime probe")));
    }

    #[test]
    fn empty_probe_output_yields_uninitialized_probe() {
        let parsed = parse_libass_verbose_output("");
        assert!(!parsed.libass_initialized);
        assert_eq!(parsed.harfbuzz_available, None);
        assert_eq!(parsed.fribidi_available, None);
    }

    #[test]
    fn tokenized_filter_detection_ignores_descriptions_and_matches_exact_names() {
        let fake_filters = "\
Filters:
  ... scale             V->V       Scale the input video (not subtitles or ass)
  T.. subtitles         V->V       Render text subtitles onto input video using libass.
  ... ass               V->V       Render ASS subtitles onto input video.
";
        assert!(has_ffmpeg_filter(fake_filters, "subtitles"));
        assert!(has_ffmpeg_filter(fake_filters, "ass"));
        assert!(!has_ffmpeg_filter(
            " ... scale V->V Scale video with subtitles and ass text\n",
            "subtitles"
        ));
        assert!(!has_ffmpeg_filter(
            " ... scale V->V Scale video with subtitles and ass text\n",
            "ass"
        ));
    }
}
