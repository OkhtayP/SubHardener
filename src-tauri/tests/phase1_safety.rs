use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use subhardener_lib::engine::AppState;
use subhardener_lib::filter::build_subtitle_filter;
use subhardener_lib::fs_safety::{AtomicOutput, validate_conversion_paths};
use subhardener_lib::media::{check_tools_status, probe_media_path, tool_command};
use subhardener_lib::models::{SubtitleSource, SubtitleStyle};

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "subhardener-it-{name}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn ffmpeg_burn_in_with_complex_persian_and_special_char_paths_and_atomic_commit() {
    let tools = check_tools_status();
    assert!(tools.ffmpeg_available, "ffmpeg must be available for test");
    assert!(
        tools.ffprobe_available,
        "ffprobe must be available for test"
    );

    let dir = temp_test_dir("complex-path");
    let nested = dir.join("پوشه فیلم [1080p], نسخه'1");
    fs::create_dir_all(&nested).unwrap();

    let input_video = nested.join("ویدئو اصلی [x264], Ocean's 11.mp4");
    let subtitle_file = nested.join("زیرنویس فارسی [FA], Part 1; v=2'.srt");
    let final_output = nested.join("خروجی نهایی [HardSub].mp4");

    // Generate a 1-second synthetic H.264 clip with silent audio.
    let gen_status = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=navy:s=320x180:d=1",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=channel_layout=stereo:sample_rate=44100",
            "-t",
            "1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(&input_video)
        .status()
        .expect("failed to generate synthetic video");
    assert!(gen_status.success());

    fs::write(
        &subtitle_file,
        "1\n00:00:00,000 --> 00:00:00,900\nسلام دنیا — تست مسیر پیچیده\n",
    )
    .unwrap();

    // Verify ffprobe parses the Persian/special-char path cleanly.
    let probed = probe_media_path(&input_video).expect("probe should succeed");
    assert_eq!(probed.width, Some(320));
    assert_eq!(probed.height, Some(180));
    assert_eq!(probed.audio_streams.len(), 1);

    // Validate paths and reserve atomic output.
    validate_conversion_paths(&input_video, &final_output).expect("paths should validate");
    let atomic = AtomicOutput::reserve(&final_output).expect("atomic reserve should succeed");

    let style = SubtitleStyle {
        font_name: "DejaVu Sans".into(),
        font_size: 20,
        outline: 2,
        bottom_margin: 16,
        ..SubtitleStyle::default()
    };
    let filter = build_subtitle_filter(
        &input_video,
        &SubtitleSource::External {
            subtitle_path: subtitle_file.to_string_lossy().to_string(),
        },
        &style,
    )
    .expect("subtitle filter should build");

    let burn = tool_command("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&input_video)
        .args([
            "-vf",
            &filter,
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(atomic.temp_path())
        .status()
        .expect("failed to run ffmpeg burn-in");
    assert!(
        burn.success(),
        "FFmpeg burn-in must succeed on complex path"
    );

    let temp_copy = atomic.temp_path().to_path_buf();
    let published = atomic.commit().expect("atomic commit must succeed");
    assert_eq!(published, final_output);
    assert!(final_output.is_file());
    assert!(
        !temp_copy.exists(),
        "temp file must be removed after commit"
    );

    let out_info = probe_media_path(&final_output).expect("output probe must succeed");
    assert_eq!(out_info.video_codec.as_deref(), Some("h264"));
    assert_eq!(out_info.width, Some(320));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn app_state_cleanup_on_exit_removes_only_temp_file() {
    let dir = temp_test_dir("exit-cleanup");
    let user_file = dir.join("user-important.mp4");
    let temp_file = dir.join(".subhardener-tmp-test.mp4");
    fs::write(&user_file, b"USER_SAFE").unwrap();
    fs::write(&temp_file, b"TEMP_PARTIAL").unwrap();

    let state = AppState::default();
    *state.active_temp_path.lock().unwrap() = Some(temp_file.clone());
    state.cleanup_on_exit();

    assert!(
        !temp_file.exists(),
        "active temp file must be deleted on exit"
    );
    assert_eq!(fs::read(&user_file).unwrap(), b"USER_SAFE");

    let _ = fs::remove_dir_all(&dir);
}
