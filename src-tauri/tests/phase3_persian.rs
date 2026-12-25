use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use subhardener_lib::capabilities::{
    ParsedLibassProbe, evaluate_persian_capabilities, inspect_persian_capabilities,
};
use subhardener_lib::engine::{AppState, execute_conversion_with_progress};
use subhardener_lib::fonts::{
    DiscoveredFont, discover_system_fonts, extract_ttf_family_names, pick_best_persian_font,
};
use subhardener_lib::media::{inspect_external_subtitle_path, tool_command};
use subhardener_lib::models::{
    AudioSettings, ConversionRequest, OutputSettings, SubtitleSource, SubtitleStyle,
};
use subhardener_lib::subtitle_encoding::{
    DetectedEncoding, MAX_TEXT_SUBTITLE_BYTES, detect_subtitle_encoding, prepare_working_subtitle,
};

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "subhardener-p3-{name}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Generates a 1.5s solid dark-slate (#161b22) 1280x720 test video so burned subtitle pixels
/// can be reliably detected and measured.
fn generate_dark_video(path: &Path) {
    let status = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x161b22:s=1280x720:r=24:d=1.5",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .status()
        .expect("failed to generate test video");
    assert!(status.success(), "ffmpeg test video generation failed");
}

/// Extracts a raw RGB24 frame at timestamp `ts` (e.g. "0.75") and returns (width, height, rgb_bytes).
fn extract_rgb_frame(video: &Path, ts: &str) -> (usize, usize, Vec<u8>) {
    let out = tool_command("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-ss", ts, "-i"])
        .arg(video)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .expect("failed to extract raw frame");
    assert!(out.status.success(), "ffmpeg frame extraction failed");
    let w = 1280usize;
    let h = 720usize;
    assert_eq!(
        out.stdout.len(),
        w * h * 3,
        "unexpected RGB24 frame byte length"
    );
    (w, h, out.stdout)
}

/// Counts pixels in vertical band `y_start..y_end` that differ significantly from the #161b22 background.
fn count_bright_pixels(
    rgb: &[u8],
    w: usize,
    y_start: usize,
    y_end: usize,
    min_luma: u16,
) -> (usize, Option<(usize, usize)>) {
    let mut count = 0usize;
    let mut min_y = usize::MAX;
    let mut max_y = 0usize;
    for y in y_start..y_end {
        for x in 0..w {
            let idx = (y * w + x) * 3;
            let r = rgb[idx] as u16;
            let g = rgb[idx + 1] as u16;
            let b = rgb[idx + 2] as u16;
            let luma = (r + g + b) / 3;
            if luma >= min_luma {
                count += 1;
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }
    let y_span = if count > 0 {
        Some((min_y, max_y))
    } else {
        None
    };
    (count, y_span)
}

/// Counts pixels matching a specific RGB predicate in vertical band `y_start..y_end`.
fn count_color_pixels<F>(rgb: &[u8], w: usize, y_start: usize, y_end: usize, pred: F) -> usize
where
    F: Fn(u8, u8, u8) -> bool,
{
    let mut count = 0usize;
    for y in y_start..y_end {
        for x in 0..w {
            let idx = (y * w + x) * 3;
            if pred(rgb[idx], rgb[idx + 1], rgb[idx + 2]) {
                count += 1;
            }
        }
    }
    count
}

fn persian_font_name() -> String {
    let discovered = discover_system_fonts();
    discovered
        .default_font
        .unwrap_or_else(|| "DejaVu Sans".to_string())
}

#[test]
fn host_ffmpeg_confirms_libass_harfbuzz_and_fribidi_capabilities() {
    let caps = inspect_persian_capabilities();
    assert!(caps.ffmpeg_available, "ffmpeg must be available");
    assert!(caps.ffprobe_available, "ffprobe must be available");
    assert!(
        caps.subtitles_filter_available,
        "subtitles filter must exist"
    );
    assert!(caps.libass_available, "libass must be available");
    assert_eq!(
        caps.harfbuzz_available,
        Some(true),
        "HarfBuzz must be confirmed on Linux test host"
    );
    assert_eq!(
        caps.fribidi_available,
        Some(true),
        "FriBidi must be confirmed on Linux test host"
    );
    assert_eq!(caps.persian_rendering_status, "confirmed");
}

#[test]
fn host_discovers_persian_fonts_and_handles_missing_font_or_capability_gracefully() {
    let discovered = discover_system_fonts();
    assert!(
        discovered.persian_font_count > 0,
        "at least one Persian-capable font should be discovered on test host"
    );
    assert!(discovered.default_font.is_some());

    // Simulate missing Persian font scenario
    let non_persian_only = vec![DiscoveredFont {
        family: "MonoASCII".into(),
        persian_capable: false,
        source: "test".into(),
        recommended: false,
    }];
    assert_eq!(pick_best_persian_font(&non_persian_only), None);

    // Simulate missing HarfBuzz capability scenario
    let no_hb = ParsedLibassProbe {
        libass_initialized: true,
        libass_version: Some("0.17.1".into()),
        harfbuzz_available: Some(false),
        harfbuzz_version: None,
        fribidi_available: Some(true),
        fribidi_version: Some("FriBidi 1.0.8".into()),
        font_provider: Some("directwrite".into()),
    };
    let cap = evaluate_persian_capabilities(
        true,
        Some("ffmpeg 6.1".into()),
        true,
        Some("ffprobe 6.1".into()),
        "--enable-libass",
        " ... subtitles V->V Render text subtitles.\n",
        &no_hb,
    );
    assert_eq!(cap.persian_rendering_status, "unsupported");
    assert!(cap.warnings_fa.iter().any(|w| w.contains("HarfBuzz")));
}

#[tokio::test]
async fn renders_utf8_utf8bom_utf16_and_windows1256_persian_srt_and_verifies_pixels() {
    let dir = temp_test_dir("encodings");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    // 1. UTF-8 SRT
    let utf8_path = dir.join("utf8_persian.srt");
    let utf8_text =
        "1\n00:00:00,100 --> 00:00:01,400\nسلام دنیا! پژواک چکاوک گنجشک — می‌روم (۱۴۰۵/۱۰/۰۳)\n";
    fs::write(&utf8_path, utf8_text).unwrap();

    // 2. UTF-8 BOM SRT
    let bom_path = dir.join("utf8_bom_persian.srt");
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice(utf8_text.as_bytes());
    fs::write(&bom_path, &bom_bytes).unwrap();

    // 3. UTF-16 LE SRT
    let utf16_path = dir.join("utf16le_persian.srt");
    let mut utf16_bytes = vec![0xFF, 0xFE];
    for u in utf8_text.encode_utf16() {
        utf16_bytes.extend_from_slice(&u.to_le_bytes());
    }
    fs::write(&utf16_path, &utf16_bytes).unwrap();

    // 4. Windows-1256 SRT: "سلام پچژگک، می‌روم؟"
    let cp1256_path = dir.join("win1256_persian.srt");
    let mut cp1256_bytes = Vec::new();
    cp1256_bytes.extend_from_slice(b"1\r\n00:00:00,100 --> 00:00:01,400\r\n");
    cp1256_bytes.extend_from_slice(&[
        0xD3, 0xE1, 0xC7, 0xE3, b' ', // سلام
        0x81, 0x8D, 0x8E, 0x90, 0x98, // پچژگک
        0xA1, b' ', // ،
        0xE3, 0xED, 0x9D, 0xD1, 0xE6, 0xE3, 0xBF, // می‌روم؟
    ]);
    cp1256_bytes.extend_from_slice(b"\r\n");
    fs::write(&cp1256_path, &cp1256_bytes).unwrap();

    let cases: [(&str, &Path, &str, Vec<u8>); 4] = [
        ("utf8", &utf8_path, "UTF-8", utf8_text.as_bytes().to_vec()),
        ("utf8bom", &bom_path, "UTF-8 (BOM)", bom_bytes),
        ("utf16le", &utf16_path, "UTF-16 LE", utf16_bytes),
        (
            "win1256",
            &cp1256_path,
            "Windows-1256 (فارسی/عربی)",
            cp1256_bytes,
        ),
    ];

    let state = AppState::default();
    for (label, sub_path, expected_enc, orig_bytes) in cases {
        let check = inspect_external_subtitle_path(sub_path).unwrap();
        assert!(check.supported, "{label} must be supported");
        assert_eq!(
            check.detected_encoding.as_deref(),
            Some(expected_enc),
            "wrong detected encoding for {label}"
        );

        let out = dir.join(format!("out_{label}.mp4"));
        let req = ConversionRequest {
            input_path: input.to_string_lossy().to_string(),
            output_path: out.to_string_lossy().to_string(),
            subtitle_source: SubtitleSource::External {
                subtitle_path: sub_path.to_string_lossy().to_string(),
            },
            style: SubtitleStyle {
                font_name: font.clone(),
                font_size: 30,
                outline: 2,
                bottom_margin: 36,
                ..SubtitleStyle::default()
            },
            output_settings: OutputSettings::default(),
            audio_settings: AudioSettings::default(),
        };

        execute_conversion_with_progress(&state, req, |_| {})
            .await
            .unwrap_or_else(|e| panic!("conversion failed for {label}: {e}"));

        // Verify original subtitle file was never modified.
        assert_eq!(
            fs::read(sub_path).unwrap(),
            orig_bytes,
            "original subtitle file {label} must remain unmodified"
        );

        // Extract frame at 0.75s and verify real subtitle pixels were rendered in bottom half.
        let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
        let (bright_bottom, span) = count_bright_pixels(&rgb, w, h / 2, h, 140);
        assert!(
            bright_bottom > 400,
            "{label}: expected rendered Persian subtitle pixels in bottom half, found {bright_bottom}"
        );
        assert!(span.is_some());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_persian_ass_preserving_multiple_styles_colors_and_positioning() {
    let dir = temp_test_dir("ass-styles");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    let ass_path = dir.join("styled_persian.ass");
    // TopTitle: Cyan (&H00FFFF00 in ASS BGR -> R=0, G=255, B=255) positioned at top (Alignment 8)
    // MainPersian: Yellow (&H0000FFFF in ASS BGR -> R=255, G=255, B=0) positioned at bottom (Alignment 2)
    let ass_content = format!(
        "\
[Script Info]
ScriptType: v4.00+
PlayResX: 1280
PlayResY: 720
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: MainPersian,{font},44,&H0000FFFF,&H000000FF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,3,2,2,40,40,45,1
Style: TopTitle,{font},38,&H00FFFF00,&H000000FF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,2,1,8,40,40,35,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.10,0:00:01.40,TopTitle,,0,0,0,,{{\\an8}}عنوان بالا: تست SubHardener ASS
Dialogue: 0,0:00:00.10,0:00:01.40,MainPersian,,0,0,0,,زیرنویس فارسی پایین صفحه با استایل اصلی و رنگ زرد
"
    );
    fs::write(&ass_path, &ass_content).unwrap();

    let check = inspect_external_subtitle_path(&ass_path).unwrap();
    assert!(check.supported);
    assert!(check.is_ass_or_ssa);
    assert!(check.has_custom_styles);
    assert_eq!(check.style_count, 2);
    assert!(check.has_override_tags);

    let out = dir.join("out_ass_preserved.mp4");
    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: ass_path.to_string_lossy().to_string(),
        },
        style: SubtitleStyle {
            font_name: font,
            preserve_ass_style: true,
            ..SubtitleStyle::default()
        },
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("ASS conversion must succeed");

    let (w, h, rgb) = extract_rgb_frame(&out, "0.75");

    // Verify TopTitle cyan pixels in top third (G > 170, B > 170, R < 90)
    let cyan_top = count_color_pixels(&rgb, w, 0, h / 3, |r, g, b| g > 170 && b > 170 && r < 90);
    // Verify MainPersian yellow pixels in bottom third (R > 170, G > 170, B < 90)
    let yellow_bottom = count_color_pixels(&rgb, w, (h * 2) / 3, h, |r, g, b| {
        r > 170 && g > 170 && b < 90
    });

    assert!(
        cyan_top > 300,
        "expected preserved ASS cyan TopTitle in top band, found {cyan_top} pixels"
    );
    assert!(
        yellow_bottom > 400,
        "expected preserved ASS yellow MainPersian in bottom band, found {yellow_bottom} pixels"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_mixed_persian_english_and_long_multiline_subtitles() {
    let dir = temp_test_dir("mixed-multiline");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    let sub_path = dir.join("mixed_multiline.srt");
    fs::write(
        &sub_path,
        "\
1
00:00:00,100 --> 00:00:01,400
نرم‌افزار SubHardener 1.0 برای تبدیل فایل‌های MKV و MP4 طراحی شده است.
این خط دوم یک جمله طولانی فارسی با اعداد ۱۴۰۵ و 2026 و علائم «نگارشی»، ؛ ؟ است!
خط سوم برای بررسی ارتفاع چندخطی و چیدمان راست‌به‌چپ روی تلویزیون.
",
    )
    .unwrap();

    let out = dir.join("out_multiline.mp4");
    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: sub_path.to_string_lossy().to_string(),
        },
        style: SubtitleStyle {
            font_name: font,
            font_size: 28,
            outline: 2,
            bottom_margin: 30,
            ..SubtitleStyle::default()
        },
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("mixed multiline conversion must succeed");

    let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
    let (bright_count, span) = count_bright_pixels(&rgb, w, h / 3, h, 140);
    let (min_y, max_y) = span.expect("expected rendered multiline pixels");
    let vertical_height = max_y - min_y;

    assert!(
        bright_count > 1500,
        "expected substantial multi-line rendered pixels, got {bright_count}"
    );
    assert!(
        vertical_height > 70,
        "expected 3-line subtitle vertical span > 70px, got {vertical_height}px"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rejects_unidentifiable_encoding_before_ffmpeg_without_output_or_temp_leak() {
    let dir = temp_test_dir("unknown-enc");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);

    let bad_sub = dir.join("unknown_encoding.srt");
    fs::write(
        &bad_sub,
        b"1\n00:00:00,000 --> 00:00:01,000\n\xE9\xE8\xEA\xEB\xFC\xFB\xA3\xA5\xB2\xB3\n",
    )
    .unwrap();

    let out = dir.join("should_not_exist.mp4");
    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: bad_sub.to_string_lossy().to_string(),
        },
        style: SubtitleStyle::default(),
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    let err = execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect_err("unknown encoding must be rejected");
    assert!(
        err.contains("انکدینگ") || err.contains("UTF-8"),
        "expected Persian encoding error, got: {err}"
    );
    assert!(!out.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_utf16be_bomless_utf16le_and_cp1256_diacritics_without_corruption() {
    let dir = temp_test_dir("p31-encodings");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    let sample = "1\n00:00:00,100 --> 00:00:01,400\nسلام فارسی با نسخه 1.0.0-rc.1 و پژواک\n";

    // UTF-16 BE with BOM
    let utf16be_path = dir.join("utf16be.srt");
    let mut utf16be_bytes = vec![0xFE, 0xFF];
    for u in sample.encode_utf16() {
        utf16be_bytes.extend_from_slice(&u.to_be_bytes());
    }
    fs::write(&utf16be_path, &utf16be_bytes).unwrap();

    // BOM-less UTF-16 LE
    let bomless_path = dir.join("bomless_utf16le.srt");
    let mut bomless_bytes = Vec::new();
    for u in sample.encode_utf16() {
        bomless_bytes.extend_from_slice(&u.to_le_bytes());
    }
    fs::write(&bomless_path, &bomless_bytes).unwrap();

    // Windows-1256 with diacritics (0xF5 tanwin fath, 0xF8 fatha, 0xFA damma) and 0xF4 (ô)
    let cp1256_diac_path = dir.join("cp1256_diacritics.srt");
    let mut cp1256_diac = Vec::new();
    cp1256_diac.extend_from_slice(b"1\r\n00:00:00,100 --> 00:00:01,400\r\n");
    cp1256_diac.extend_from_slice(&[
        0xD3, 0xE1, 0xC7, 0xE3, b' ', 0xCF, 0xE6, 0xD3, 0xCA, 0xC7, 0xE4, b' ', 0xDA, 0xD2, 0xED,
        0xD2, 0xA1, b' ', 0x81, 0x8E, 0xE6, 0xC7, 0x98, b' ', 0x8D, 0x98, 0xC7, 0xE6, 0x98, b' ',
        0x90, 0xE4, 0xCC, 0xD4, 0x98, b' ', 0xD3, 0xF3, 0xE1, 0xC7, 0xE3, 0xF0, b' ', 0xD4, 0xF5,
        0xE3, 0xF8, 0xD3, 0xFA, b' ', b'h', 0xF4, b't', b'e', b'l',
    ]);
    cp1256_diac.extend_from_slice(b"\r\n");
    fs::write(&cp1256_diac_path, &cp1256_diac).unwrap();

    // Verify exact CP1256 diacritic decoding (regression check for 0xF4..0xFA)
    let report_diac = detect_subtitle_encoding(&cp1256_diac, "srt").unwrap();
    assert_eq!(report_diac.encoding, DetectedEncoding::Windows1256);
    let decoded_diac = report_diac.decoded_text.expect("CP1256 must decode");
    assert!(decoded_diac.contains("h\u{00F4}tel"));
    assert!(decoded_diac.contains('\u{064F}')); // 0xF5 = damma
    assert!(decoded_diac.contains('\u{0651}')); // 0xF8 = shadda
    assert!(decoded_diac.contains('\u{0652}')); // 0xFA = sukun

    // Verify Windows-1251 Cyrillic is rejected (not misclassified as CP1256)
    let cp1251_cyrillic = b"1\n00:00:00,100 --> 00:00:01,400\n\xCF\xF0\xE8\xE2\xE5\xF2 \xEC\xE8\xF0, \xFD\xF2\xEE \xF2\xE5\xF1\xF2\n";
    let cyr_report = detect_subtitle_encoding(cp1251_cyrillic, "srt").unwrap();
    assert_eq!(cyr_report.encoding, DetectedEncoding::Unknown);

    let state = AppState::default();
    for (label, path) in [
        ("utf16be", &utf16be_path),
        ("bomless_utf16le", &bomless_path),
        ("cp1256_diac", &cp1256_diac_path),
    ] {
        let out = dir.join(format!("out_{label}.mp4"));
        let req = ConversionRequest {
            input_path: input.to_string_lossy().to_string(),
            output_path: out.to_string_lossy().to_string(),
            subtitle_source: SubtitleSource::External {
                subtitle_path: path.to_string_lossy().to_string(),
            },
            style: SubtitleStyle {
                font_name: font.clone(),
                font_size: 30,
                ..SubtitleStyle::default()
            },
            output_settings: OutputSettings::default(),
            audio_settings: AudioSettings::default(),
        };
        execute_conversion_with_progress(&state, req, |_| {})
            .await
            .unwrap_or_else(|e| panic!("failed {label}: {e}"));
        let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
        let (bright, _) = count_bright_pixels(&rgb, w, h / 2, h, 140);
        assert!(
            bright > 300,
            "{label}: expected visible pixels, got {bright}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_srt_inline_an8_tag_at_top_and_preserves_webvtt_metadata() {
    let dir = temp_test_dir("p31-markup-bidi");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    // Leading {\an8} must remain outside RLE/PDF so libass places the cue at the top of the frame.
    let srt_path = dir.join("top_tag.srt");
    fs::write(
        &srt_path,
        "1\n00:00:00,100 --> 00:00:01,400\n{\\an8}<i>نسخه 1.0.0-rc.1 و https://example.com در بالای تصویر</i>\n",
    )
    .unwrap();

    let (staged_srt, _) = prepare_working_subtitle(&srt_path).unwrap();
    let staged_text = fs::read_to_string(&staged_srt.path).unwrap();
    assert!(staged_text.contains("{\\an8}<i>\u{202B}"));
    assert!(staged_text.contains("\u{2066}1.0.0-rc.1\u{2069}"));
    assert!(staged_text.contains("\u{2066}https://example.com\u{2069}"));
    drop(staged_srt);

    let out = dir.join("out_top_tag.mp4");
    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: srt_path.to_string_lossy().to_string(),
        },
        style: SubtitleStyle {
            font_name: font,
            font_size: 30,
            ..SubtitleStyle::default()
        },
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };
    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("SRT with {\\an8} must succeed");

    let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
    let (bright_top, _) = count_bright_pixels(&rgb, w, 0, h / 3, 140);
    assert!(
        bright_top > 300,
        "expected {{\\an8}} cue to render in top third, got {bright_top} bright pixels"
    );

    // WebVTT NOTE & STYLE blocks must stay untouched
    let vtt_path = dir.join("sample.vtt");
    fs::write(
        &vtt_path,
        "WEBVTT\n\nNOTE یادداشت فارسی\n\nSTYLE\n::cue { color: yellow; }\n\ncue-1\n00:00:00.100 --> 00:00:01.400\nسلام دنیا\n",
    )
    .unwrap();
    let (staged_vtt, _) = prepare_working_subtitle(&vtt_path).unwrap();
    let vtt_out = fs::read_to_string(&staged_vtt.path).unwrap();
    assert!(vtt_out.contains("NOTE یادداشت فارسی\n"));
    assert!(!vtt_out.contains("\u{202B}NOTE"));
    assert!(vtt_out.contains("\u{202B}سلام دنیا\u{202C}"));

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_ass_with_pos_karaoke_and_override_mode_switch() {
    let dir = temp_test_dir("p31-ass-advanced");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    let ass_path = dir.join("advanced.ass");
    let ass_content = format!(
        "\
[Script Info]
ScriptType: v4.00+
PlayResX: 1280
PlayResY: 720

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,{font},40,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,30,30,30,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.10,0:00:01.40,Default,,0,0,0,,{{\\pos(640,120)\\k50}}تست {{\\k50}}کارائوکه فارسی
Dialogue: 0,0:00:00.10,0:00:01.40,Default,,0,0,0,,{{\\an2}}خط دوم برای بررسی حالت بازنویسی استایل
"
    );
    fs::write(&ass_path, ass_content).unwrap();

    let state = AppState::default();
    for preserve in [true, false] {
        let out = dir.join(format!("out_preserve_{preserve}.mp4"));
        let req = ConversionRequest {
            input_path: input.to_string_lossy().to_string(),
            output_path: out.to_string_lossy().to_string(),
            subtitle_source: SubtitleSource::External {
                subtitle_path: ass_path.to_string_lossy().to_string(),
            },
            style: SubtitleStyle {
                font_name: font.clone(),
                font_size: 32,
                preserve_ass_style: preserve,
                ..SubtitleStyle::default()
            },
            output_settings: OutputSettings::default(),
            audio_settings: AudioSettings::default(),
        };
        execute_conversion_with_progress(&state, req, |_| {})
            .await
            .unwrap_or_else(|e| panic!("ASS preserve={preserve} failed: {e}"));
        let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
        let (bright_all, _) = count_bright_pixels(&rgb, w, 0, h, 140);
        assert!(
            bright_all > 400,
            "ASS preserve={preserve}: expected rendered pixels, got {bright_all}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_with_custom_fontsdir_containing_persian_and_spaces() {
    let font_candidates = [
        PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf"),
    ];
    let Some(source_font) = font_candidates.into_iter().find(|p| p.is_file()) else {
        return;
    };

    let families = extract_ttf_family_names(&source_font);
    assert!(
        !families.is_empty(),
        "SFNT parser must extract real family name from {:?}",
        source_font
    );
    let family_name = families[0].clone();

    let dir = temp_test_dir("p31-fontsdir");
    let custom_fonts_dir = dir.join("پوشه فونت تست 3.1");
    fs::create_dir_all(&custom_fonts_dir).unwrap();
    fs::copy(
        &source_font,
        custom_fonts_dir.join(source_font.file_name().unwrap()),
    )
    .unwrap();

    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let srt_path = dir.join("sub.srt");
    fs::write(
        &srt_path,
        "1\n00:00:00,100 --> 00:00:01,400\nتست پوشه فونت فارسی\n",
    )
    .unwrap();

    let out = dir.join("out_fontsdir.mp4");
    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: srt_path.to_string_lossy().to_string(),
        },
        style: SubtitleStyle {
            font_name: family_name,
            font_size: 30,
            fonts_dir: Some(custom_fonts_dir.to_string_lossy().to_string()),
            ..SubtitleStyle::default()
        },
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("conversion with Persian+spaces fontsdir must succeed");

    let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
    let (bright, _) = count_bright_pixels(&rgb, w, h / 2, h, 140);
    assert!(
        bright > 250,
        "expected rendered pixels with custom fontsdir"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn app_state_cleanup_on_exit_removes_staged_subtitle_and_temp_video() {
    let dir = temp_test_dir("p31-exit-cleanup");
    let orig_video = dir.join("original.mp4");
    let orig_sub = dir.join("original.srt");
    let temp_video = dir.join("temp_work.mp4");
    let temp_sub = dir.join("temp_staged.srt");

    fs::write(&orig_video, b"original-video").unwrap();
    fs::write(&orig_sub, b"original-sub").unwrap();
    fs::write(&temp_video, b"partial-temp-video").unwrap();
    fs::write(&temp_sub, b"staged-temp-sub").unwrap();

    let state = AppState::default();
    *state.active_temp_path.lock().unwrap() = Some(temp_video.clone());
    *state.active_temp_subtitle_path.lock().unwrap() = Some(temp_sub.clone());

    state.cleanup_on_exit();

    assert!(!temp_video.exists(), "temp video must be removed on exit");
    assert!(
        !temp_sub.exists(),
        "staged subtitle must be removed on exit"
    );
    assert!(orig_video.exists(), "original video must never be touched");
    assert!(orig_sub.exists(), "original subtitle must never be touched");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rejects_oversized_text_subtitle_above_32mib_limit() {
    let dir = temp_test_dir("p31-size-cap");
    let huge_sub = dir.join("huge.srt");
    let f = fs::File::create(&huge_sub).unwrap();
    f.set_len(MAX_TEXT_SUBTITLE_BYTES + 1024).unwrap();
    drop(f);

    let err = prepare_working_subtitle(&huge_sub)
        .expect_err("subtitle > 32 MiB must be rejected before reading into RAM");
    assert!(err.contains("حجم") && err.contains("32"));

    let inspect_err = inspect_external_subtitle_path(&huge_sub)
        .expect_err("inspect_external_subtitle_path must reject > 32 MiB subtitle");
    assert!(inspect_err.contains("حجم") && inspect_err.contains("32"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn host_capabilities_retain_resolved_ffmpeg_and_ffprobe_paths() {
    let caps = inspect_persian_capabilities();
    assert!(caps.ffmpeg_available);
    assert!(caps.ffprobe_available);

    let ffmpeg_path = caps
        .ffmpeg_path
        .as_deref()
        .expect("resolved ffmpeg_path must be populated");
    let ffprobe_path = caps
        .ffprobe_path
        .as_deref()
        .expect("resolved ffprobe_path must be populated");

    assert!(
        Path::new(ffmpeg_path).is_file(),
        "resolved ffmpeg_path must exist on disk: {ffmpeg_path}"
    );
    assert!(
        Path::new(ffprobe_path).is_file(),
        "resolved ffprobe_path must exist on disk: {ffprobe_path}"
    );
}

#[tokio::test]
async fn renders_embedded_persian_srt_in_mkv_via_normalized_extraction_without_modifying_source() {
    let dir = temp_test_dir("p32-embedded-mkv");
    let base_video = dir.join("base_dark.mp4");
    generate_dark_video(&base_video);
    let font = persian_font_name();

    // Create a Persian SRT with ZWNJ, mixed Persian/English, time, date, and version token.
    let sub_srt = dir.join("embedded_source.srt");
    fs::write(
        &sub_srt,
        "\
1
00:00:00,100 --> 00:00:01,400
ساعت 12:30 تاریخ 2026/12/25 نسخه 1.0.0-rc.1 — می‌روم به خانه!
",
    )
    .unwrap();

    // Mux video + embedded SubRip track into an MKV container.
    let mkv_input = dir.join("movie_with_persian_sub.mkv");
    let mux = tool_command("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&base_video)
        .args(["-i"])
        .arg(&sub_srt)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:0",
            "-c:v",
            "copy",
            "-c:s",
            "srt",
            "-metadata:s:s:0",
            "language=fas",
            "-metadata:s:s:0",
            "title=Persian",
        ])
        .arg(&mkv_input)
        .status()
        .expect("failed to mux test MKV with embedded SRT");
    assert!(mux.success(), "muxing embedded SRT into MKV failed");

    let mkv_before = fs::read(&mkv_input).unwrap();
    let out_mp4 = dir.join("burned_from_embedded.mp4");
    let state = AppState::default();

    let req = ConversionRequest {
        input_path: mkv_input.to_string_lossy().to_string(),
        output_path: out_mp4.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::Embedded { subtitle_index: 0 },
        style: SubtitleStyle {
            font_name: font,
            font_size: 30,
            outline: 2,
            bottom_margin: 34,
            ..SubtitleStyle::default()
        },
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("embedded Persian SRT conversion must succeed");

    // 1. Original MKV must remain completely untouched.
    assert_eq!(
        fs::read(&mkv_input).unwrap(),
        mkv_before,
        "original MKV must not be modified"
    );

    // 2. Output frame must contain rendered subtitle pixels.
    let (w, h, rgb) = extract_rgb_frame(&out_mp4, "0.75");
    let (bright, _) = count_bright_pixels(&rgb, w, h / 2, h, 140);
    assert!(
        bright > 400,
        "expected visible burned-in embedded Persian subtitle pixels, got {bright}"
    );

    // 3. No active temp paths should remain tracked after successful completion.
    assert!(state.active_temp_path.lock().unwrap().is_none());
    assert!(state.active_temp_subtitle_path.lock().unwrap().is_none());
    assert!(
        state
            .active_extracted_subtitle_path
            .lock()
            .unwrap()
            .is_none()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn subtitle_size_limit_handles_exact_boundary_and_plus_one() {
    let dir = temp_test_dir("p32-size-boundary");

    // Exact 32 MiB + 1 byte must be rejected by bounded reader without unbounded allocation.
    let over_path = dir.join("over_by_one.srt");
    let f = fs::File::create(&over_path).unwrap();
    f.set_len(MAX_TEXT_SUBTITLE_BYTES + 1).unwrap();
    drop(f);
    let err = prepare_working_subtitle(&over_path)
        .expect_err("MAX_TEXT_SUBTITLE_BYTES + 1 must be rejected");
    assert!(err.contains("حجم") && err.contains("32"));

    // Missing file must return a clear error rather than panicking.
    let missing = dir.join("does_not_exist.srt");
    assert!(prepare_working_subtitle(&missing).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn renders_opaque_background_box_with_user_selected_color() {
    let dir = temp_test_dir("p32-bg-box");
    let input = dir.join("base_dark.mp4");
    generate_dark_video(&input);
    let font = persian_font_name();

    let srt_path = dir.join("bg_box.srt");
    fs::write(
        &srt_path,
        "1\n00:00:00,100 --> 00:00:01,400\nتست کادر پس‌زمینه رنگی زیرنویس فارسی\n",
    )
    .unwrap();

    let out = dir.join("out_red_box.mp4");
    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: srt_path.to_string_lossy().to_string(),
        },
        style: SubtitleStyle {
            font_name: font,
            font_size: 30,
            outline: 2,
            bottom_margin: 36,
            text_color: Some("#ffffff".to_string()),
            background_color: Some("#cc0000".to_string()),
            ..SubtitleStyle::default()
        },
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("opaque background box conversion must succeed");

    let (w, h, rgb) = extract_rgb_frame(&out, "0.75");
    // Verify red box pixels exist in the bottom half (R > 150, G < 70, B < 70).
    let red_pixels = count_color_pixels(&rgb, w, h / 2, h, |r, g, b| r > 150 && g < 70 && b < 70);
    assert!(
        red_pixels > 1500,
        "expected red BorderStyle=3 opaque background box pixels (>1500), got {red_pixels}"
    );

    let _ = fs::remove_dir_all(&dir);
}
