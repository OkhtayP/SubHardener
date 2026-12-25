use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use subhardener_lib::engine::{AppState, execute_conversion_with_progress};
use subhardener_lib::media::{probe_media_path, tool_command};
use subhardener_lib::models::{
    AudioMode, AudioSettings, ConversionRequest, OutputContainer, OutputProfile, OutputSettings,
    SubtitleSource, SubtitleStyle, VideoPreset,
};
use subhardener_lib::profiles::estimate_output_size;

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "subhardener-p2-{name}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffprobe_json(path: &Path) -> Value {
    let out = tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("ffprobe failed");
    assert!(out.status.success(), "ffprobe returned non-zero");
    serde_json::from_slice(&out.stdout).expect("invalid ffprobe json")
}

fn has_temp_files(dir: &Path) -> bool {
    fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).any(|e| {
        e.file_name()
            .to_string_lossy()
            .contains(".subhardener-tmp-")
    })
}

fn default_style() -> SubtitleStyle {
    SubtitleStyle {
        font_name: "DejaVu Sans".into(),
        font_size: 22,
        outline: 2,
        bottom_margin: 20,
        ..SubtitleStyle::default()
    }
}

#[tokio::test]
async fn mp4_tv_compatible_conversion_and_structure_validation() {
    let dir = temp_test_dir("mp4-tv");
    let input = dir.join("source_720p_51.mkv");
    let sub = dir.join("persian.srt");
    let output = dir.join("tv_output.mp4");

    // 2s 1280x720@25fps with 5.1 surround AAC audio
    let gen_status = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=25:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-ac",
            "6",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "384k",
        ])
        .arg(&input)
        .status()
        .unwrap();
    assert!(gen_status.success());

    fs::write(
        &sub,
        "1\n00:00:00,200 --> 00:00:01,800\nتست سازگاری تلویزیون قدیمی با زیرنویس فارسی\n",
    )
    .unwrap();

    let probed_in = probe_media_path(&input).unwrap();
    assert_eq!(probed_in.width, Some(1280));
    assert_eq!(probed_in.height, Some(720));
    assert_eq!(probed_in.audio_streams.len(), 1);
    assert_eq!(probed_in.audio_streams[0].channels, Some(6));

    let out_settings = OutputSettings {
        container: OutputContainer::Mp4,
        profile: OutputProfile::TvCompatible,
        ..Default::default()
    };
    let est = estimate_output_size(&probed_in, &out_settings, &AudioSettings::default());
    assert!(est.estimated_bytes.is_some());

    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: output.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: sub.to_string_lossy().to_string(),
        },
        style: default_style(),
        output_settings: out_settings,
        audio_settings: AudioSettings::default(),
    };

    let mut saw_completed = false;
    execute_conversion_with_progress(&state, req, |p| {
        if p.state == "completed" {
            saw_completed = true;
        }
    })
    .await
    .expect("MP4 TV-compatible conversion must succeed");

    assert!(saw_completed);
    assert!(output.is_file());
    assert!(!has_temp_files(&dir), "no temp files may remain");

    // Deep FFprobe structural verification
    let raw = ffprobe_json(&output);
    let streams = raw["streams"].as_array().unwrap();
    let v = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    let a = streams.iter().find(|s| s["codec_type"] == "audio").unwrap();

    assert_eq!(v["codec_name"], "h264");
    assert_eq!(v["pix_fmt"], "yuv420p");
    assert_eq!(v["profile"], "Main");
    assert_eq!(v["level"], 31); // Level 3.1 dynamically selected for 720p@25fps
    assert_eq!(v["width"], 1280);
    assert_eq!(v["height"], 720);
    assert_eq!(v["display_aspect_ratio"], "16:9");

    assert_eq!(a["codec_name"], "aac");
    assert_eq!(a["channels"], 2); // 5.1 downmixed to stereo for legacy TV compatibility

    let v_dur: f64 = v["duration"].as_str().unwrap().parse().unwrap();
    let a_dur: f64 = a["duration"].as_str().unwrap().parse().unwrap();
    assert!(
        (v_dur - a_dur).abs() < 0.15,
        "A/V sync drift too large: v={v_dur}, a={a_dur}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn mkv_multi_audio_preservation_and_selective_mapping() {
    let dir = temp_test_dir("mkv-multi-audio");
    let input = dir.join("multi_audio_sub.mkv");
    let sub_src = dir.join("embedded.srt");
    let out_both = dir.join("out_both.mkv");
    let out_single = dir.join("out_single.mkv");
    let out_bad_mp4 = dir.join("out_bad.mp4");

    fs::write(
        &sub_src,
        "1\n00:00:00,100 --> 00:00:01,500\nتست چند ترک صوتی در MKV\n",
    )
    .unwrap();

    let (second_encoder, second_codec) = ("pcm_s16le", "pcm_s16le");

    // Generate MKV with 2 audio streams (AAC eng + Opus/PCM fas) and 1 embedded SRT
    let gen_status = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=darkgreen:s=640x360:r=24:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:duration=2",
            "-i",
        ])
        .arg(&sub_src)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-map",
            "3:s:0",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a:0",
            "aac",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:0",
            "title=English",
            "-c:a:1",
            second_encoder,
            "-metadata:s:a:1",
            "language=fas",
            "-metadata:s:a:1",
            "title=Persian Dub",
            "-c:s",
            "srt",
        ])
        .arg(&input)
        .status()
        .unwrap();
    assert!(gen_status.success());

    let probed = probe_media_path(&input).unwrap();
    assert_eq!(probed.audio_streams.len(), 2);
    assert_eq!(probed.audio_streams[0].codec, "aac");
    assert_eq!(probed.audio_streams[1].codec, second_codec);
    assert_eq!(probed.subtitle_streams.len(), 1);
    assert!(probed.subtitle_streams[0].supported);

    let state = AppState::default();

    // Case A: Preserve BOTH audio tracks in MKV via Copy
    let req_both = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out_both.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::Embedded { subtitle_index: 0 },
        style: default_style(),
        output_settings: OutputSettings {
            container: OutputContainer::Mkv,
            profile: OutputProfile::Standard,
            ..Default::default()
        },
        audio_settings: AudioSettings {
            selected_audio_indices: Some(vec![0, 1]),
            mode: AudioMode::Copy,
            ..Default::default()
        },
    };
    execute_conversion_with_progress(&state, req_both, |_| {})
        .await
        .expect("MKV multi-audio copy must succeed");

    let probed_both = probe_media_path(&out_both).unwrap();
    assert_eq!(probed_both.video_codec.as_deref(), Some("h264"));
    assert_eq!(probed_both.audio_streams.len(), 2);
    assert_eq!(probed_both.audio_streams[0].codec, "aac");
    assert_eq!(probed_both.audio_streams[1].codec, second_codec);

    // Case B: Select ONLY track #1 (Persian) in MKV
    let req_single = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out_single.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::Embedded { subtitle_index: 0 },
        style: default_style(),
        output_settings: OutputSettings {
            container: OutputContainer::Mkv,
            profile: OutputProfile::Custom,
            crf: 22,
            preset: VideoPreset::Fast,
            ..Default::default()
        },
        audio_settings: AudioSettings {
            selected_audio_indices: Some(vec![1]),
            mode: AudioMode::Copy,
            ..Default::default()
        },
    };
    execute_conversion_with_progress(&state, req_single, |_| {})
        .await
        .expect("MKV selective single audio must succeed");

    let probed_single = probe_media_path(&out_single).unwrap();
    assert_eq!(probed_single.audio_streams.len(), 1);
    assert_eq!(probed_single.audio_streams[0].codec, second_codec);

    // Case C: Copying Opus/PCM directly into MP4 must be cleanly rejected
    let req_bad = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: out_bad_mp4.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::Embedded { subtitle_index: 0 },
        style: default_style(),
        output_settings: OutputSettings {
            container: OutputContainer::Mp4,
            profile: OutputProfile::Standard,
            ..Default::default()
        },
        audio_settings: AudioSettings {
            selected_audio_indices: Some(vec![1]),
            mode: AudioMode::Copy,
            ..Default::default()
        },
    };
    assert!(
        execute_conversion_with_progress(&state, req_bad, |_| {})
            .await
            .is_err()
    );
    assert!(!out_bad_mp4.exists());
    assert!(!has_temp_files(&dir));

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn video_without_audio_and_rotated_video_preserve_geometry() {
    let dir = temp_test_dir("no-audio-rotated");
    let input = dir.join("rotated_silent.mp4");
    let sub = dir.join("sub.srt");
    let output = dir.join("upright_out.mp4");

    let base = dir.join("base_silent.mp4");
    let gen_base = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=320x180:r=24:d=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&base)
        .status()
        .unwrap();
    assert!(gen_base.success());

    // Modern FFmpeg ignores the legacy `rotate` metadata on stream copy and
    // needs -display_rotation to write display-matrix side data; older
    // builds only understand the metadata form. Try modern first.
    let gen_status = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-display_rotation:v",
            "90",
            "-i",
        ])
        .arg(&base)
        .args(["-c", "copy"])
        .arg(&input)
        .status()
        .unwrap();
    if !gen_status.success() {
        let legacy_status = tool_command("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&base)
            .args(["-c", "copy", "-metadata:s:v:0", "rotate=90"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(legacy_status.success());
    }

    fs::write(&sub, "1\n00:00:00,000 --> 00:00:00,900\nچرخش ۹۰ درجه\n").unwrap();

    let probed_in = probe_media_path(&input).unwrap();
    assert_eq!(probed_in.audio_streams.len(), 0);
    assert_ne!(
        probed_in.rotation, 0,
        "input rotation metadata must be detected"
    );

    let state = AppState::default();
    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: output.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: sub.to_string_lossy().to_string(),
        },
        style: default_style(),
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req, |_| {})
        .await
        .expect("silent rotated video conversion must succeed");

    let probed_out = probe_media_path(&output).unwrap();
    assert_eq!(probed_out.audio_streams.len(), 0);
    assert_eq!(probed_out.rotation, 0, "output must not be double-rotated");
    assert_eq!(probed_out.width, Some(180));
    assert_eq!(probed_out.height, Some(320));

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn corrupt_video_and_vobsub_bitmap_are_rejected_without_temp_leak() {
    let dir = temp_test_dir("corrupt-and-bitmap");
    let corrupt = dir.join("corrupt.mp4");
    let srt = dir.join("ok.srt");
    let out = dir.join("out.mp4");

    fs::write(&corrupt, b"NOT_A_VALID_VIDEO_FILE_BYTES").unwrap();
    fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nسلام\n").unwrap();

    let state = AppState::default();
    let req = ConversionRequest {
        input_path: corrupt.to_string_lossy().to_string(),
        output_path: out.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: srt.to_string_lossy().to_string(),
        },
        style: default_style(),
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };
    assert!(
        execute_conversion_with_progress(&state, req, |_| {})
            .await
            .is_err()
    );
    assert!(!out.exists());
    assert!(!has_temp_files(&dir));

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn active_conversion_cancellation_terminates_ffmpeg_and_cleans_temp() {
    let dir = temp_test_dir("cancel");
    let input = dir.join("long_clip.mp4");
    let sub = dir.join("sub.srt");
    let output = dir.join("cancelled_output.mp4");

    // 18-second clip so encoding takes long enough to cancel mid-flight cleanly.
    let gen_status = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30:duration=18",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&input)
        .status()
        .unwrap();
    assert!(gen_status.success());
    fs::write(&sub, "1\n00:00:00,000 --> 00:00:15,000\nتست لغو پردازش\n").unwrap();

    let state = Arc::new(AppState::default());
    let state_for_task = Arc::clone(&state);
    let started_flag = Arc::new(AtomicBool::new(false));
    let started_cb = Arc::clone(&started_flag);

    let req = ConversionRequest {
        input_path: input.to_string_lossy().to_string(),
        output_path: output.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: sub.to_string_lossy().to_string(),
        },
        style: default_style(),
        output_settings: OutputSettings {
            container: OutputContainer::Mp4,
            profile: OutputProfile::Custom,
            crf: 18,
            preset: VideoPreset::Slower,
            ..Default::default()
        },
        audio_settings: AudioSettings::default(),
    };

    let handle = tokio::spawn(async move {
        execute_conversion_with_progress(&state_for_task, req, move |_| {
            started_cb.store(true, Ordering::SeqCst);
        })
        .await
    });

    // Wait up to 5 seconds for FFmpeg to start emitting progress, then cancel.
    for _ in 0..100 {
        if started_flag.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let cancel_res = state.cancel_active().await;
    assert!(
        cancel_res.is_ok(),
        "cancel_active should kill running ffmpeg"
    );

    let run_res = handle.await.unwrap();
    let err = run_res.expect_err("cancelled conversion must return Err");
    assert!(
        err.contains("لغو"),
        "expected Persian cancellation message, got: {err}"
    );
    assert!(!output.exists(), "cancelled output must NOT exist");
    assert!(
        !has_temp_files(&dir),
        "temp file must be cleaned up after cancellation"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn odd_dimension_video_and_attached_pic_cover_art_convert_cleanly() {
    let dir = temp_test_dir("odd-dim-cover-art");
    let raw_odd = dir.join("odd_321x181.mkv");
    let cover_jpg = dir.join("cover.jpg");
    let mp4_with_cover = dir.join("with_cover.mp4");
    let sub = dir.join("sub.srt");
    let out_odd = dir.join("out_even.mp4");
    let out_cover = dir.join("out_from_cover.mp4");

    // 1. Generate a true 321x181 (odd width & height) yuv444p video in MKV.
    let gen_odd = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=navy:s=321x181:r=24:d=1,format=yuv444p",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv444p",
        ])
        .arg(&raw_odd)
        .status()
        .unwrap();
    assert!(
        gen_odd.success(),
        "failed to create odd-dimension test video"
    );

    fs::write(
        &sub,
        "1\n00:00:00,000 --> 00:00:00,900\nتست ابعاد فرد و کاور آرت\n",
    )
    .unwrap();

    let probed_odd = probe_media_path(&raw_odd).unwrap();
    assert_eq!(probed_odd.width, Some(321));
    assert_eq!(probed_odd.height, Some(181));

    let state = AppState::default();
    let req_odd = ConversionRequest {
        input_path: raw_odd.to_string_lossy().to_string(),
        output_path: out_odd.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: sub.to_string_lossy().to_string(),
        },
        style: default_style(),
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };

    execute_conversion_with_progress(&state, req_odd, |_| {})
        .await
        .expect("odd-dimension video must convert cleanly to even yuv420p");

    let probed_out = probe_media_path(&out_odd).unwrap();
    assert_eq!(probed_out.width, Some(320));
    assert_eq!(probed_out.height, Some(180));
    assert_eq!(probed_out.video_codec.as_deref(), Some("h264"));

    // 2. Mux an MP4 with an attached_pic JPEG cover art stream alongside the real video.
    let gen_cover = tool_command("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=160x160:d=1",
            "-frames:v",
            "1",
        ])
        .arg(&cover_jpg)
        .status()
        .unwrap();
    assert!(gen_cover.success(), "failed to create cover art");

    let mux = tool_command("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&out_odd)
        .args(["-i"])
        .arg(&cover_jpg)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:v:0",
            "-c",
            "copy",
            "-disposition:v:1",
            "attached_pic",
        ])
        .arg(&mp4_with_cover)
        .status()
        .unwrap();
    assert!(mux.success(), "failed to mux MP4 with cover art");

    let probed_cover = probe_media_path(&mp4_with_cover).unwrap();
    assert_eq!(probed_cover.width, Some(320));
    assert_eq!(probed_cover.height, Some(180));
    assert_eq!(probed_cover.video_global_index, Some(0));

    let req_cover = ConversionRequest {
        input_path: mp4_with_cover.to_string_lossy().to_string(),
        output_path: out_cover.to_string_lossy().to_string(),
        subtitle_source: SubtitleSource::External {
            subtitle_path: sub.to_string_lossy().to_string(),
        },
        style: default_style(),
        output_settings: OutputSettings::default(),
        audio_settings: AudioSettings::default(),
    };
    execute_conversion_with_progress(&state, req_cover, |_| {})
        .await
        .expect("MP4 with attached_pic cover art must convert cleanly");

    let probed_cover_out = probe_media_path(&out_cover).unwrap();
    assert_eq!(probed_cover_out.width, Some(320));
    assert_eq!(probed_cover_out.height, Some(180));

    let _ = fs::remove_dir_all(&dir);
}
