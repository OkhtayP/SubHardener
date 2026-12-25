use crate::models::{
    AudioMode, AudioSettings, AudioStream, EncoderMode, MediaInfo, OutputContainer, OutputProfile,
    OutputSettings, SizeEstimate, VideoPreset,
};

/// Concrete H.264 encoder chosen for a conversion. `Software` is libx264;
/// the rest are GPU encoders that must be probed at runtime (see `encoder.rs`)
/// because being compiled into FFmpeg does not mean the hardware/driver works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoEncoder {
    #[default]
    Software,
    Nvenc,
    Qsv,
    Amf,
}

impl VideoEncoder {
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Software => "libx264",
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Software => "libx264 (CPU)",
            Self::Nvenc => "NVENC (GPU)",
            Self::Qsv => "Quick Sync (GPU)",
            Self::Amf => "AMF (GPU)",
        }
    }

    pub fn is_hardware(self) -> bool {
        self != Self::Software
    }

    /// Pixel format fed to the encoder. QSV only accepts NV12 (or QSV surfaces);
    /// the others take the yuv420p frames the subtitle filter produces.
    pub fn pixel_format(self) -> &'static str {
        match self {
            Self::Qsv => "nv12",
            _ => "yuv420p",
        }
    }
}

/// Appends the video-encoder arguments for `plan.encoder`.
///
/// Quality mapping is deliberately conservative so switching to a GPU encoder
/// does not silently drop quality versus the x264 CRF the user picked: the
/// same numeric value is used as NVENC CQ / QSV global quality / AMF QP,
/// which typically spends *more* bitrate than x264 at that CRF.
pub fn append_video_encoder_args(args: &mut Vec<String>, plan: &ResolvedEncodingPlan) {
    args.extend([
        "-c:v".into(),
        plan.encoder.ffmpeg_name().into(),
        "-profile:v".into(),
        plan.h264_profile.to_string(),
    ]);
    match plan.encoder {
        VideoEncoder::Software => {
            args.extend([
                "-preset".into(),
                plan.preset.as_ffmpeg_str().to_string(),
                "-crf".into(),
                plan.crf.to_string(),
            ]);
        }
        VideoEncoder::Nvenc => {
            let preset = match plan.preset {
                VideoPreset::Ultrafast | VideoPreset::Superfast => "p2",
                VideoPreset::Veryfast | VideoPreset::Faster => "p4",
                VideoPreset::Fast | VideoPreset::Medium => "p5",
                VideoPreset::Slow | VideoPreset::Slower | VideoPreset::Veryslow => "p7",
            };
            args.extend([
                "-preset".into(),
                preset.into(),
                "-tune".into(),
                "hq".into(),
                "-rc".into(),
                "vbr".into(),
                "-cq".into(),
                plan.crf.to_string(),
                "-b:v".into(),
                "0".into(),
                "-spatial-aq".into(),
                "1".into(),
            ]);
        }
        VideoEncoder::Qsv => {
            let preset = match plan.preset {
                VideoPreset::Ultrafast | VideoPreset::Superfast | VideoPreset::Veryfast => {
                    "veryfast"
                }
                VideoPreset::Faster => "faster",
                VideoPreset::Fast => "fast",
                VideoPreset::Medium => "medium",
                VideoPreset::Slow => "slow",
                VideoPreset::Slower => "slower",
                VideoPreset::Veryslow => "veryslow",
            };
            args.extend([
                "-preset".into(),
                preset.into(),
                "-global_quality".into(),
                plan.crf.to_string(),
                "-look_ahead".into(),
                "1".into(),
            ]);
        }
        VideoEncoder::Amf => {
            let quality = match plan.preset {
                VideoPreset::Ultrafast
                | VideoPreset::Superfast
                | VideoPreset::Veryfast
                | VideoPreset::Faster => "speed",
                VideoPreset::Fast | VideoPreset::Medium => "balanced",
                VideoPreset::Slow | VideoPreset::Slower | VideoPreset::Veryslow => "quality",
            };
            args.extend([
                "-usage".into(),
                "transcoding".into(),
                "-quality".into(),
                quality.into(),
                "-rc".into(),
                "cqp".into(),
                "-qp_i".into(),
                plan.crf.to_string(),
                "-qp_p".into(),
                plan.crf.saturating_add(2).min(51).to_string(),
                "-qp_b".into(),
                plan.crf.saturating_add(4).min(51).to_string(),
            ]);
        }
    }
    args.extend(["-pix_fmt".into(), plan.encoder.pixel_format().into()]);
}


#[derive(Debug, Clone)]
pub struct ResolvedAudioPlan {
    pub audio_index: usize,
    pub copy: bool,
    pub bitrate_kbps: Option<u32>,
    pub downmix_stereo: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedEncodingPlan {
    pub container: OutputContainer,
    pub profile: OutputProfile,
    pub crf: u8,
    pub preset: VideoPreset,
    pub h264_profile: &'static str,
    pub h264_level: Option<&'static str>,
    pub maxrate_kbps: Option<u32>,
    pub bufsize_kbps: Option<u32>,
    pub encoder_mode: EncoderMode,
    /// Concrete encoder; starts as software and is upgraded by the runtime
    /// hardware probe in `encoder.rs` when a GPU encoder actually works.
    pub encoder: VideoEncoder,
    pub audio_plans: Vec<ResolvedAudioPlan>,
}

/// Official ITU-T H.264 / ISO 14496-10 Annex A Table A-1 level limits:
/// `(level_str, max_frame_mbs (MaxFS), max_mbs_per_sec (MaxMBPS))`.
const H264_LEVEL_LIMITS: &[(&str, u64, u64)] = &[
    ("3.0", 1_620, 40_500),
    ("3.1", 3_600, 108_000),
    ("3.2", 5_120, 216_000),
    ("4.0", 8_192, 245_760),
    ("4.2", 8_704, 522_240),
    ("5.0", 22_080, 589_824),
    ("5.1", 36_864, 983_040),
    ("5.2", 36_864, 2_073_600),
    ("6.0", 139_264, 4_177_920),
    ("6.1", 139_264, 8_355_840),
    ("6.2", 139_264, 16_711_680),
];

/// Computes a valid H.264 level from video dimensions and frame rate per H.264 Annex A Table A-1.
///
/// Rejects invalid dimensions/FPS and dimensions or frame rates exceeding H.264 Level 6.2
/// instead of silently falling back to Level 5.2.
pub fn compute_h264_level(
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f64>,
) -> Result<&'static str, String> {
    let w = width.unwrap_or(1920);
    let h = height.unwrap_or(1080);
    let f = fps.unwrap_or(30.0);

    if w < 16 || h < 16 {
        return Err(format!("ابعاد ویدئو ({w}×{h}) برای کدک H.264 معتبر نیست."));
    }
    if !f.is_finite() || f <= 0.0 {
        return Err("نرخ فریم ویدئو (FPS) معتبر نیست.".to_string());
    }

    let mb_w = w.div_ceil(16) as u64;
    let mb_h = h.div_ceil(16) as u64;
    let frame_mbs = mb_w.saturating_mul(mb_h);
    let mbs_per_sec_f = (frame_mbs as f64) * f;
    if !mbs_per_sec_f.is_finite() || mbs_per_sec_f > (u64::MAX as f64) {
        return Err(format!(
            "ابعاد ({w}×{h}) یا نرخ فریم ({f:.2} fps) فراتر از محدوده استاندارد H.264 است."
        ));
    }
    let mbs_per_sec = mbs_per_sec_f.ceil() as u64;

    for &(level, max_fs, max_mbps) in H264_LEVEL_LIMITS {
        if frame_mbs <= max_fs && mbs_per_sec <= max_mbps {
            return Ok(level);
        }
    }

    Err(format!(
        "ویدئو با ابعاد {w}×{h} و نرخ فریم {f:.2} fps فراتر از حداکثر سطح استاندارد H.264 (Level 6.2) است و قابل انکود با این پروفایل نیست."
    ))
}

pub fn is_audio_codec_mp4_compatible(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "aac" | "mp3" | "ac3" | "eac3" | "alac"
    )
}

pub fn is_audio_codec_tv_mp4_safe(codec: &str) -> bool {
    matches!(codec.to_ascii_lowercase().as_str(), "aac" | "mp3" | "ac3")
}

/// Chooses an AAC-LC bitrate that avoids unwanted audio quality degradation based on
/// channel count and original stream bitrate.
pub fn recommended_aac_bitrate_kbps(
    stream: &AudioStream,
    downmix_stereo: bool,
    high_quality: bool,
    custom_kbps: Option<u32>,
) -> u32 {
    if let Some(custom) = custom_kbps {
        return custom.clamp(96, 512);
    }

    let effective_channels = if downmix_stereo {
        2
    } else {
        stream.channels.unwrap_or(2)
    };
    let source_kbps = stream.bit_rate.map(|b| (b / 1000) as u32);

    let base = match effective_channels {
        0..=1 => {
            if high_quality {
                128
            } else {
                112
            }
        }
        2 => {
            if high_quality {
                256
            } else {
                192
            }
        }
        3..=6 => {
            if high_quality {
                448
            } else {
                384
            }
        }
        _ => 512,
    };

    // Never unnecessarily degrade a higher-bitrate stereo/surround source if we are re-encoding.
    match source_kbps {
        Some(src) if src > base && effective_channels <= 2 => src.min(320),
        Some(src) if src > base && effective_channels > 2 => src.min(512),
        _ => base,
    }
}

pub fn resolve_encoding_plan(
    media: &MediaInfo,
    output_settings: &OutputSettings,
    audio_settings: &AudioSettings,
) -> Result<ResolvedEncodingPlan, String> {
    if output_settings.profile == OutputProfile::Custom && !(14..=32).contains(&output_settings.crf)
    {
        return Err("مقدار CRF باید بین 14 تا 32 باشد.".to_string());
    }

    if let Some(kbps) = audio_settings.aac_bitrate_kbps
        && !(64..=512).contains(&kbps)
    {
        return Err("بیت‌ریت صوتی AAC باید بین 64 تا 512 کیلوبیت بر ثانیه باشد.".to_string());
    }

    let (crf, preset, h264_profile, h264_level, maxrate_kbps, bufsize_kbps) = match output_settings
        .profile
    {
        OutputProfile::Standard => (20, VideoPreset::Veryfast, "high", None, None, None),
        OutputProfile::TvCompatible => {
            let level = compute_h264_level(media.width, media.height, media.fps)?;
            // Legacy / hardware TV H.264 Main decoders do not support Level 6.x (8K).
            if matches!(level, "6.0" | "6.1" | "6.2") {
                return Err(format!(
                    "پروفایل سازگار با تلویزیون (H.264 Main) حداکثر تا 4K@60fps (Level 5.2) را پشتیبانی می‌کند؛ این ویدئو نیازمند Level {level} است. از پروفایل استاندارد یا کیفیت بالا استفاده کن."
                ));
            }
            // Main profile + dynamically valid level + VBV ceiling for hardware TV decoders.
            let (maxrate, bufsize) = match level {
                "3.0" => (6_000, 12_000),
                "3.1" => (10_000, 20_000),
                "3.2" | "4.0" | "4.2" => (16_000, 32_000),
                _ => (25_000, 50_000),
            };
            (
                21,
                VideoPreset::Faster,
                "main",
                Some(level),
                Some(maxrate),
                Some(bufsize),
            )
        }
        OutputProfile::HighQuality => (17, VideoPreset::Slow, "high", None, None, None),
        OutputProfile::Custom => (
            output_settings.crf,
            output_settings.preset,
            "high",
            None,
            None,
            None,
        ),
    };

    // Resolve selected audio streams (supports 0 audio streams cleanly).
    let selected_indices: Vec<usize> = match &audio_settings.selected_audio_indices {
        Some(indices) => {
            let mut deduped = Vec::new();
            for &idx in indices {
                if idx >= media.audio_streams.len() {
                    return Err(format!("ترک صوتی شماره {} در فایل وجود ندارد.", idx + 1));
                }
                if !deduped.contains(&idx) {
                    deduped.push(idx);
                }
            }
            deduped
        }
        None => (0..media.audio_streams.len()).collect(),
    };

    let mut audio_plans = Vec::with_capacity(selected_indices.len());
    let is_tv_profile = output_settings.profile == OutputProfile::TvCompatible;
    let is_hq_profile = output_settings.profile == OutputProfile::HighQuality;

    for idx in selected_indices {
        let stream = &media.audio_streams[idx];
        let wants_downmix =
            (audio_settings.stereo_downmix || is_tv_profile) && stream.channels.unwrap_or(2) > 2;

        let (copy, downmix_stereo) = match audio_settings.mode {
            AudioMode::Copy => {
                if output_settings.container == OutputContainer::Mp4
                    && !is_audio_codec_mp4_compatible(&stream.codec)
                {
                    return Err(format!(
                        "کدک صوتی '{}' با کپی مستقیم در کانتینر MP4 سازگار نیست. یا حالت صدا را روی AAC/خودکار بگذار یا فرمت خروجی MKV را انتخاب کن.",
                        stream.codec
                    ));
                }
                (true, false)
            }
            AudioMode::Aac => (false, wants_downmix),
            AudioMode::Auto => match output_settings.container {
                OutputContainer::Mkv => {
                    if is_tv_profile && wants_downmix {
                        (false, true)
                    } else if is_tv_profile && !is_audio_codec_tv_mp4_safe(&stream.codec) {
                        (false, wants_downmix)
                    } else {
                        // MKV supports almost all audio codecs cleanly via stream copy.
                        (true, false)
                    }
                }
                OutputContainer::Mp4 => {
                    let compatible = if is_tv_profile {
                        is_audio_codec_tv_mp4_safe(&stream.codec) && !wants_downmix
                    } else {
                        is_audio_codec_mp4_compatible(&stream.codec)
                    };
                    (compatible, !compatible && wants_downmix)
                }
            },
        };

        let bitrate_kbps = if copy {
            None
        } else {
            Some(recommended_aac_bitrate_kbps(
                stream,
                downmix_stereo,
                is_hq_profile,
                audio_settings.aac_bitrate_kbps,
            ))
        };

        audio_plans.push(ResolvedAudioPlan {
            audio_index: idx,
            copy,
            bitrate_kbps,
            downmix_stereo,
        });
    }

    Ok(ResolvedEncodingPlan {
        container: output_settings.container,
        profile: output_settings.profile,
        crf,
        preset,
        h264_profile,
        h264_level,
        maxrate_kbps,
        bufsize_kbps,
        encoder_mode: output_settings.encoder_mode,
        encoder: VideoEncoder::Software,
        audio_plans,
    })
}

/// Estimates output file size (clearly marked as approximate).
pub fn estimate_output_size(
    media: &MediaInfo,
    output_settings: &OutputSettings,
    audio_settings: &AudioSettings,
) -> SizeEstimate {
    let disclaimer =
        "این مقدار صرفاً تخمینی است و حجم واقعی به پیچیدگی تصویر و صحنه‌های ویدئو بستگی دارد."
            .to_string();

    if !media.duration_known || media.duration_seconds <= 0.0 {
        return SizeEstimate {
            estimated_bytes: None,
            min_bytes: None,
            max_bytes: None,
            disclaimer,
        };
    }

    let plan = match resolve_encoding_plan(media, output_settings, audio_settings) {
        Ok(p) => p,
        Err(_) => {
            return SizeEstimate {
                estimated_bytes: None,
                min_bytes: None,
                max_bytes: None,
                disclaimer,
            };
        }
    };

    let pixels = (media.width.unwrap_or(1920) as f64) * (media.height.unwrap_or(1080) as f64);
    let fps = media.fps.unwrap_or(24.0).clamp(10.0, 60.0);

    // Baseline H.264 bitrate at CRF 20 for 1080p@24fps ~ 4.2 Mbps, scaled by pixels, fps & CRF.
    let pixel_scale = (pixels / (1920.0 * 1080.0)).clamp(0.12, 4.5);
    let fps_scale = (fps / 24.0).clamp(0.6, 2.2);
    let crf_delta = 20.0 - (plan.crf as f64);
    let crf_factor = 2.0_f64.powf(crf_delta / 6.0);
    let mut video_bps = 4_200_000.0 * pixel_scale * fps_scale * crf_factor;

    // Anchor gently toward source bitrate if known so low-bitrate inputs aren't wildly overestimated.
    if let Some(src_bps) = media.bit_rate
        && src_bps > 100_000
    {
        video_bps = (video_bps * 0.6 + (src_bps as f64) * 0.4).min(src_bps as f64 * 1.6);
    }

    let audio_bps: f64 = plan
        .audio_plans
        .iter()
        .map(|a| {
            if a.copy {
                media
                    .audio_streams
                    .get(a.audio_index)
                    .and_then(|s| s.bit_rate)
                    .unwrap_or(192_000) as f64
            } else {
                (a.bitrate_kbps.unwrap_or(192) as f64) * 1000.0
            }
        })
        .sum();

    let total_bytes = ((video_bps + audio_bps) / 8.0) * media.duration_seconds * 1.02;
    let est = total_bytes.max(1024.0) as u64;

    SizeEstimate {
        estimated_bytes: Some(est),
        min_bytes: Some((est as f64 * 0.72) as u64),
        max_bytes: Some((est as f64 * 1.35) as u64),
        disclaimer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_media(width: u32, height: u32, fps: f64, audio_codecs: &[(&str, u32)]) -> MediaInfo {
        MediaInfo {
            path: "sample.mkv".into(),
            file_name: "sample.mkv".into(),
            format_name: "matroska".into(),
            duration_seconds: 120.0,
            duration_known: true,
            size_bytes: Some(50_000_000),
            bit_rate: Some(3_500_000),
            video_codec: Some("h264".into()),
            video_global_index: Some(0),
            width: Some(width),
            height: Some(height),
            fps: Some(fps),
            sample_aspect_ratio: Some("1:1".into()),
            display_aspect_ratio: Some("16:9".into()),
            rotation: 0,
            audio_streams: audio_codecs
                .iter()
                .enumerate()
                .map(|(i, (codec, ch))| AudioStream {
                    audio_index: i,
                    global_index: (i + 1) as u32,
                    codec: (*codec).into(),
                    channels: Some(*ch),
                    channel_layout: Some(if *ch == 6 {
                        "5.1".into()
                    } else {
                        "stereo".into()
                    }),
                    sample_rate: Some(48000),
                    bit_rate: Some(if *ch == 6 { 384_000 } else { 192_000 }),
                    language: Some("eng".into()),
                    title: None,
                    is_default: i == 0,
                })
                .collect(),
            subtitle_streams: vec![],
        }
    }

    #[test]
    fn h264_level_adapts_to_resolution_and_fps() {
        assert_eq!(
            compute_h264_level(Some(720), Some(480), Some(24.0)).unwrap(),
            "3.0"
        );
        assert_eq!(
            compute_h264_level(Some(1280), Some(720), Some(30.0)).unwrap(),
            "3.1"
        );
        assert_eq!(
            compute_h264_level(Some(1280), Some(720), Some(60.0)).unwrap(),
            "3.2"
        );
        assert_eq!(
            compute_h264_level(Some(1920), Some(1080), Some(24.0)).unwrap(),
            "4.0"
        );
        assert_eq!(
            compute_h264_level(Some(1920), Some(1080), Some(60.0)).unwrap(),
            "4.2"
        );
        assert_eq!(
            compute_h264_level(Some(3840), Some(2160), Some(30.0)).unwrap(),
            "5.1"
        );
        assert_eq!(
            compute_h264_level(Some(3840), Some(2160), Some(60.0)).unwrap(),
            "5.2"
        );
    }

    #[test]
    fn h264_level_handles_8k_boundaries_excessive_fps_and_tv_compatible_limits() {
        // 8K (7680x4320 -> 480x270 = 129,600 MBs <= 139,264 MaxFS)
        assert_eq!(
            compute_h264_level(Some(7680), Some(4320), Some(30.0)).unwrap(),
            "6.0"
        );
        assert_eq!(
            compute_h264_level(Some(7680), Some(4320), Some(60.0)).unwrap(),
            "6.1"
        );
        assert_eq!(
            compute_h264_level(Some(7680), Some(4320), Some(120.0)).unwrap(),
            "6.2"
        );
        // Excessive FPS at 8K exceeds Level 6.2 (MaxMBPS = 16,711,680) -> must return Err!
        assert!(compute_h264_level(Some(7680), Some(4320), Some(240.0)).is_err());
        // Beyond 8K dimensions (16K) -> must return Err, never silently return 5.2!
        assert!(compute_h264_level(Some(15360), Some(8640), Some(30.0)).is_err());
        // Invalid dimensions / non-positive FPS
        assert!(compute_h264_level(Some(0), Some(1080), Some(30.0)).is_err());
        assert!(compute_h264_level(Some(1920), Some(1080), Some(0.0)).is_err());

        // TV Compatible profile must reject 8K (Level 6.x) with clear error
        let media_8k = sample_media(7680, 4320, 30.0, &[("aac", 2)]);
        let tv_out = OutputSettings {
            container: OutputContainer::Mp4,
            profile: OutputProfile::TvCompatible,
            ..Default::default()
        };
        let err = resolve_encoding_plan(&media_8k, &tv_out, &AudioSettings::default())
            .expect_err("TV Compatible must reject 8K / Level 6.x");
        assert!(err.contains("Level 6.0") || err.contains("5.2"));
    }

    #[test]
    fn mp4_copy_rejects_incompatible_audio_codec() {
        let media = sample_media(1920, 1080, 24.0, &[("vorbis", 2)]);
        let out = OutputSettings {
            container: OutputContainer::Mp4,
            profile: OutputProfile::Standard,
            ..Default::default()
        };
        let audio = AudioSettings {
            mode: AudioMode::Copy,
            ..Default::default()
        };
        assert!(resolve_encoding_plan(&media, &out, &audio).is_err());
    }

    #[test]
    fn mkv_preserves_multiple_audio_tracks_with_copy() {
        let media = sample_media(1920, 1080, 24.0, &[("dts", 6), ("aac", 2)]);
        let out = OutputSettings {
            container: OutputContainer::Mkv,
            profile: OutputProfile::Standard,
            ..Default::default()
        };
        let audio = AudioSettings {
            selected_audio_indices: Some(vec![0, 1]),
            mode: AudioMode::Auto,
            ..Default::default()
        };
        let plan = resolve_encoding_plan(&media, &out, &audio).unwrap();
        assert_eq!(plan.audio_plans.len(), 2);
        assert!(plan.audio_plans[0].copy);
        assert!(plan.audio_plans[1].copy);
    }

    #[test]
    fn tv_compatible_downmixes_surround_and_uses_main_profile() {
        let media = sample_media(1920, 1080, 25.0, &[("dts", 6)]);
        let out = OutputSettings {
            container: OutputContainer::Mp4,
            profile: OutputProfile::TvCompatible,
            ..Default::default()
        };
        let plan = resolve_encoding_plan(&media, &out, &AudioSettings::default()).unwrap();
        assert_eq!(plan.h264_profile, "main");
        assert_eq!(plan.h264_level, Some("4.0"));
        assert!(!plan.audio_plans[0].copy);
        assert!(plan.audio_plans[0].downmix_stereo);
    }

    #[test]
    fn custom_crf_bounds_are_validated() {
        let media = sample_media(1280, 720, 24.0, &[]);
        let bad = OutputSettings {
            profile: OutputProfile::Custom,
            crf: 50,
            ..Default::default()
        };
        assert!(resolve_encoding_plan(&media, &bad, &AudioSettings::default()).is_err());
    }

    #[test]
    fn default_profiles_use_fast_presets_at_same_crf() {
        // Regression guard for the "processing is very slow" report: Standard
        // and TV Compatible must not go back to x264 medium.
        let media = sample_media(1920, 1080, 24.0, &[("aac", 2)]);
        let standard = resolve_encoding_plan(
            &media,
            &OutputSettings::default(),
            &AudioSettings::default(),
        )
        .unwrap();
        assert_eq!(standard.preset, VideoPreset::Veryfast);
        assert_eq!(standard.crf, 20);
        assert_eq!(standard.encoder, VideoEncoder::Software);

        let tv = resolve_encoding_plan(
            &media,
            &OutputSettings {
                profile: OutputProfile::TvCompatible,
                ..Default::default()
            },
            &AudioSettings::default(),
        )
        .unwrap();
        assert_eq!(tv.preset, VideoPreset::Faster);
        assert_eq!(tv.crf, 21);
    }

    #[test]
    fn encoder_args_map_quality_conservatively_per_encoder() {
        let media = sample_media(1920, 1080, 24.0, &[]);
        let mut plan = resolve_encoding_plan(
            &media,
            &OutputSettings::default(),
            &AudioSettings::default(),
        )
        .unwrap();

        let mut args = Vec::new();
        append_video_encoder_args(&mut args, &plan);
        assert!(args.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert!(args.windows(2).any(|w| w == ["-preset", "veryfast"]));
        assert!(args.windows(2).any(|w| w == ["-crf", "20"]));

        plan.encoder = VideoEncoder::Nvenc;
        let mut args = Vec::new();
        append_video_encoder_args(&mut args, &plan);
        assert!(args.windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        assert!(args.windows(2).any(|w| w == ["-cq", "20"]));
        assert!(!args.iter().any(|a| a == "-crf"));

        plan.encoder = VideoEncoder::Qsv;
        let mut args = Vec::new();
        append_video_encoder_args(&mut args, &plan);
        assert!(args.windows(2).any(|w| w == ["-c:v", "h264_qsv"]));
        assert!(args.windows(2).any(|w| w == ["-global_quality", "20"]));
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "nv12"]));

        plan.encoder = VideoEncoder::Amf;
        let mut args = Vec::new();
        append_video_encoder_args(&mut args, &plan);
        assert!(args.windows(2).any(|w| w == ["-c:v", "h264_amf"]));
        assert!(args.windows(2).any(|w| w == ["-qp_i", "20"]));
        assert!(args.windows(2).any(|w| w == ["-qp_p", "22"]));
    }

    #[test]
    fn zero_audio_streams_resolves_cleanly() {
        let media = sample_media(1280, 720, 24.0, &[]);
        let plan = resolve_encoding_plan(
            &media,
            &OutputSettings::default(),
            &AudioSettings::default(),
        )
        .unwrap();
        assert!(plan.audio_plans.is_empty());
    }
}
