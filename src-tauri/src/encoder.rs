//! Runtime selection of a hardware H.264 encoder (NVENC / Quick Sync / AMF).
//!
//! Being listed by `ffmpeg -encoders` only proves the encoder was compiled in;
//! it says nothing about the GPU, driver, resolution or profile. Every
//! candidate is therefore verified with a real 2-frame encode at the source
//! resolution/profile before it is trusted, and any failure falls back to
//! libx264. Results are cached for the process lifetime so the probe cost is
//! paid once, not per conversion.
//!
//! Note: the Lite installer's minimal FFmpeg build ships only libx264, so on
//! Lite this always resolves to software (the faster default preset still
//! applies). The Full build / a system FFmpeg can use the GPU.

use crate::media::{run_command_with_limits, tool_command_path};
use crate::models::{EncoderMode, MediaInfo, OutputProfile, VideoPreset};
use crate::profiles::{ResolvedEncodingPlan, VideoEncoder, append_video_encoder_args};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const ENCODERS_LIST_TIMEOUT: Duration = Duration::from_secs(5);
const ENCODER_PROBE_TIMEOUT: Duration = Duration::from_secs(8);

/// Hardware encoders in preference order. NVENC first (best quality/speed),
/// then Intel Quick Sync (present on most laptops), then AMD AMF.
const HARDWARE_CANDIDATES: [VideoEncoder; 3] =
    [VideoEncoder::Nvenc, VideoEncoder::Qsv, VideoEncoder::Amf];

type ProbeCacheKey = (
    PathBuf,
    VideoEncoder,
    u32,
    u32,
    &'static str,
    Option<&'static str>,
    u8,
    VideoPreset,
);

fn listed_encoders_cache() -> &'static Mutex<HashMap<PathBuf, Vec<VideoEncoder>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Vec<VideoEncoder>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn probe_cache() -> &'static Mutex<HashMap<ProbeCacheKey, bool>> {
    static CACHE: OnceLock<Mutex<HashMap<ProbeCacheKey, bool>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Parses `ffmpeg -encoders` output into the hardware candidates it lists,
/// in preference order. Exact token match on the encoder-name column so a
/// description mentioning e.g. "nvenc" cannot produce a false positive.
pub fn parse_hardware_encoders(encoders_output: &str) -> Vec<VideoEncoder> {
    let listed: Vec<&str> = encoders_output
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    HARDWARE_CANDIDATES
        .into_iter()
        .filter(|candidate| listed.contains(&candidate.ffmpeg_name()))
        .collect()
}

/// Whether hardware encoding is allowed for this plan/media at all.
///
/// TV Compatible and High Quality stay on libx264 on purpose: the former has
/// strict Main-profile/VBV ceilings for legacy TVs that GPU rate control does
/// not guarantee, and the latter is an explicit quality-over-speed choice.
/// Above 4K or 120 fps, GPU encoder support varies too much by generation to
/// trust without a software retry path.
pub fn hardware_encoding_allowed(plan: &ResolvedEncodingPlan, media: &MediaInfo) -> bool {
    if plan.encoder_mode == EncoderMode::Software {
        return false;
    }
    if matches!(
        plan.profile,
        OutputProfile::TvCompatible | OutputProfile::HighQuality
    ) {
        return false;
    }
    let width = media.width.unwrap_or(1920);
    let height = media.height.unwrap_or(1080);
    if width > 3840 || height > 2160 {
        return false;
    }
    if media.fps.is_some_and(|fps| fps > 120.0) {
        return false;
    }
    true
}

/// Builds the 2-frame probe encode used to verify a candidate encoder at the
/// real output resolution, profile, level and quality settings.
pub fn build_encoder_probe_args(
    encoder: VideoEncoder,
    plan: &ResolvedEncodingPlan,
    width: u32,
    height: u32,
    fps: f64,
) -> Vec<String> {
    let mut probe_plan = plan.clone();
    probe_plan.encoder = encoder;

    let mut args: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    if encoder == VideoEncoder::Qsv {
        args.extend([
            "-init_hw_device".into(),
            "qsv=hw".into(),
            "-filter_hw_device".into(),
            "hw".into(),
        ]);
    }
    let rate = if fps.is_finite() && fps > 0.0 {
        fps.clamp(1.0, 120.0)
    } else {
        30.0
    };
    args.extend([
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("color=c=black:s={width}x{height}:r={rate}"),
        "-frames:v".into(),
        "2".into(),
        "-vf".into(),
        format!("format={}", encoder.pixel_format()),
    ]);
    append_video_encoder_args(&mut args, &probe_plan);
    if let Some(level) = plan.h264_level {
        args.extend(["-level:v".into(), level.to_string()]);
    }
    args.extend(["-an".into(), "-f".into(), "null".into(), "-".into()]);
    args
}

fn listed_hardware_encoders(ffmpeg_bin: &Path) -> Vec<VideoEncoder> {
    if let Ok(cache) = listed_encoders_cache().lock()
        && let Some(cached) = cache.get(ffmpeg_bin)
    {
        return cached.clone();
    }
    let mut cmd = tool_command_path(ffmpeg_bin);
    cmd.args(["-hide_banner", "-encoders"]);
    let found = run_command_with_limits(cmd, ENCODERS_LIST_TIMEOUT, 1024 * 1024, 64 * 1024)
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_hardware_encoders(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default();
    if let Ok(mut cache) = listed_encoders_cache().lock() {
        cache.insert(ffmpeg_bin.to_path_buf(), found.clone());
    }
    found
}

fn probe_encoder(
    ffmpeg_bin: &Path,
    encoder: VideoEncoder,
    plan: &ResolvedEncodingPlan,
    width: u32,
    height: u32,
    fps: f64,
) -> bool {
    let key: ProbeCacheKey = (
        ffmpeg_bin.to_path_buf(),
        encoder,
        width,
        height,
        plan.h264_profile,
        plan.h264_level,
        plan.crf,
        plan.preset,
    );
    if let Ok(cache) = probe_cache().lock()
        && let Some(cached) = cache.get(&key)
    {
        return *cached;
    }
    let mut cmd = tool_command_path(ffmpeg_bin);
    cmd.args(build_encoder_probe_args(encoder, plan, width, height, fps));
    let works = run_command_with_limits(cmd, ENCODER_PROBE_TIMEOUT, 64 * 1024, 256 * 1024)
        .map(|out| out.status.success())
        .unwrap_or(false);
    if let Ok(mut cache) = probe_cache().lock() {
        cache.insert(key, works);
    }
    works
}

/// Picks the encoder for one conversion: the first hardware candidate that is
/// both compiled into this FFmpeg and proven to encode at the source
/// resolution, otherwise libx264. Blocking (spawns short FFmpeg probes);
/// call from `spawn_blocking`.
pub fn select_video_encoder(
    ffmpeg_bin: &Path,
    plan: &ResolvedEncodingPlan,
    media: &MediaInfo,
) -> VideoEncoder {
    if !hardware_encoding_allowed(plan, media) {
        return VideoEncoder::Software;
    }
    // Probe at the real (even-adjusted) output size so resolution/profile
    // limits of the GPU are exercised, not just encoder presence.
    let width = media.width.unwrap_or(1920) & !1;
    let height = media.height.unwrap_or(1080) & !1;
    let fps = media.fps.unwrap_or(30.0);
    for candidate in listed_hardware_encoders(ffmpeg_bin) {
        if probe_encoder(ffmpeg_bin, candidate, plan, width.max(16), height.max(16), fps) {
            return candidate;
        }
    }
    VideoEncoder::Software
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AudioSettings, OutputSettings};
    use crate::profiles::resolve_encoding_plan;

    fn sample_media(width: u32, height: u32) -> MediaInfo {
        MediaInfo {
            path: "sample.mkv".into(),
            file_name: "sample.mkv".into(),
            format_name: "matroska".into(),
            duration_seconds: 120.0,
            duration_known: true,
            size_bytes: None,
            bit_rate: None,
            video_codec: Some("h264".into()),
            video_global_index: Some(0),
            width: Some(width),
            height: Some(height),
            fps: Some(24.0),
            sample_aspect_ratio: None,
            display_aspect_ratio: None,
            rotation: 0,
            audio_streams: vec![],
            subtitle_streams: vec![],
        }
    }

    fn plan_for(profile: OutputProfile, mode: EncoderMode) -> ResolvedEncodingPlan {
        let media = sample_media(1920, 1080);
        let out = OutputSettings {
            profile,
            encoder_mode: mode,
            ..Default::default()
        };
        resolve_encoding_plan(&media, &out, &AudioSettings::default()).unwrap()
    }

    #[test]
    fn parses_only_exact_hardware_encoder_names_in_preference_order() {
        let output = "\
Encoders:
 V....D libx264              libx264 H.264
 V....D h264_amf             AMD AMF H.264 Encoder
 V....D h264_qsv             Intel Quick Sync
 V....D h264_nvenc           NVIDIA NVENC
 V..... libx265              mentions h264_nvenc in description only
";
        assert_eq!(
            parse_hardware_encoders(output),
            vec![VideoEncoder::Nvenc, VideoEncoder::Qsv, VideoEncoder::Amf]
        );
        assert!(parse_hardware_encoders(" V....D libx264 x264\n").is_empty());
    }

    #[test]
    fn hardware_gating_respects_mode_profile_and_resolution() {
        let media = sample_media(1920, 1080);
        assert!(hardware_encoding_allowed(
            &plan_for(OutputProfile::Standard, EncoderMode::Auto),
            &media
        ));
        assert!(!hardware_encoding_allowed(
            &plan_for(OutputProfile::Standard, EncoderMode::Software),
            &media
        ));
        assert!(!hardware_encoding_allowed(
            &plan_for(OutputProfile::TvCompatible, EncoderMode::Hardware),
            &media
        ));
        assert!(!hardware_encoding_allowed(
            &plan_for(OutputProfile::HighQuality, EncoderMode::Auto),
            &media
        ));
        let media_8k = sample_media(7680, 4320);
        assert!(!hardware_encoding_allowed(
            &plan_for(OutputProfile::Standard, EncoderMode::Auto),
            &media_8k
        ));
    }

    #[test]
    fn probe_args_exercise_real_encoder_settings() {
        let plan = plan_for(OutputProfile::Standard, EncoderMode::Auto);
        let nvenc = build_encoder_probe_args(VideoEncoder::Nvenc, &plan, 1920, 1080, 24.0);
        assert!(nvenc.windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        assert!(nvenc.iter().any(|a| a.contains("1920x1080")));

        let qsv = build_encoder_probe_args(VideoEncoder::Qsv, &plan, 1280, 720, 30.0);
        assert!(qsv.windows(2).any(|w| w == ["-init_hw_device", "qsv=hw"]));
        assert!(qsv.windows(2).any(|w| w == ["-pix_fmt", "nv12"]));
    }
}
