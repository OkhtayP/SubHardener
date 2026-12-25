use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub ffmpeg_available: bool,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_available: bool,
    pub ffprobe_version: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub path: String,
    pub file_name: String,
    pub format_name: String,
    pub duration_seconds: f64,
    pub duration_known: bool,
    pub size_bytes: Option<u64>,
    pub bit_rate: Option<u64>,
    pub video_codec: Option<String>,
    pub video_global_index: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub sample_aspect_ratio: Option<String>,
    pub display_aspect_ratio: Option<String>,
    pub rotation: i32,
    pub audio_streams: Vec<AudioStream>,
    pub subtitle_streams: Vec<SubtitleStream>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStream {
    /// Ordinal index among audio streams (used for FFmpeg `-map 0:a:<n>`).
    pub audio_index: usize,
    pub global_index: u32,
    pub codec: String,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub sample_rate: Option<u32>,
    pub bit_rate: Option<u64>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleStream {
    /// Subtitle ordinal used by FFmpeg's subtitles filter `si` option.
    pub subtitle_index: usize,
    pub global_index: u32,
    pub codec: String,
    pub subtitle_kind: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub supported: bool,
    pub unsupported_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitleCheck {
    pub path: String,
    pub format_label: String,
    pub is_bitmap: bool,
    pub supported: bool,
    pub message: String,
    pub detected_encoding: Option<String>,
    pub encoding_confidence: Option<String>,
    pub needs_normalization: bool,
    pub is_ass_or_ssa: bool,
    pub has_custom_styles: bool,
    pub style_count: usize,
    pub has_override_tags: bool,
    pub referenced_fonts: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OutputContainer {
    #[default]
    Mp4,
    Mkv,
}

impl OutputContainer {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" => Some(Self::Mp4),
            "mkv" => Some(Self::Mkv),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OutputProfile {
    #[default]
    Standard,
    TvCompatible,
    HighQuality,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum VideoPreset {
    Ultrafast,
    Superfast,
    #[default]
    Veryfast,
    Faster,
    Fast,
    Medium,
    Slow,
    Slower,
    Veryslow,
}

impl VideoPreset {
    pub fn as_ffmpeg_str(self) -> &'static str {
        match self {
            Self::Ultrafast => "ultrafast",
            Self::Superfast => "superfast",
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
            Self::Veryslow => "veryslow",
        }
    }
}

/// Which H.264 encoder family to use. `Auto`/`Hardware` probe for a working
/// GPU encoder (NVENC/QSV/AMF) at conversion time and fall back to libx264;
/// `Software` always uses libx264.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum EncoderMode {
    #[default]
    Auto,
    Hardware,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AudioMode {
    #[default]
    Auto,
    Copy,
    Aac,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSettings {
    #[serde(default)]
    pub container: OutputContainer,
    #[serde(default)]
    pub profile: OutputProfile,
    #[serde(default = "default_crf")]
    pub crf: u8,
    #[serde(default)]
    pub preset: VideoPreset,
    #[serde(default)]
    pub encoder_mode: EncoderMode,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            container: OutputContainer::Mp4,
            profile: OutputProfile::Standard,
            crf: default_crf(),
            preset: VideoPreset::Veryfast,
            encoder_mode: EncoderMode::Auto,
        }
    }
}

fn default_crf() -> u8 {
    20
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioSettings {
    /// Selected audio stream ordinals (`0..audio_streams.len()`).
    /// `None` means select all available audio streams (preserving backward compatibility).
    #[serde(default)]
    pub selected_audio_indices: Option<Vec<usize>>,
    #[serde(default)]
    pub mode: AudioMode,
    /// Optional custom AAC bitrate in kbps (e.g. 192, 256, 384).
    #[serde(default)]
    pub aac_bitrate_kbps: Option<u32>,
    /// Downmix >2ch audio to stereo for legacy TVs when re-encoding to AAC.
    #[serde(default)]
    pub stereo_downmix: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionRequest {
    pub input_path: String,
    pub output_path: String,
    pub subtitle_source: SubtitleSource,
    pub style: SubtitleStyle,
    #[serde(default)]
    pub output_settings: OutputSettings,
    #[serde(default)]
    pub audio_settings: AudioSettings,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SubtitleSource {
    Embedded {
        #[serde(rename = "subtitleIndex")]
        subtitle_index: usize,
    },
    External {
        #[serde(rename = "subtitlePath")]
        subtitle_path: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleStyle {
    pub font_name: String,
    pub font_size: u32,
    pub outline: u32,
    pub bottom_margin: u32,
    /// Preserve native ASS/SSA styling (fonts, colors, positions, overrides) instead of applying `force_style`.
    #[serde(default = "default_true")]
    pub preserve_ass_style: bool,
    /// Optional ASS alignment (1..=9 numpad layout; 2 = bottom-center, 8 = top-center).
    #[serde(default)]
    pub alignment: Option<u8>,
    /// Optional shadow depth (0..=4; defaults to 1).
    #[serde(default)]
    pub shadow: Option<u32>,
    /// Optional custom/portable fonts directory passed to libass `fontsdir`.
    #[serde(default)]
    pub fonts_dir: Option<String>,
    /// Subtitle text color as strict #RRGGBB hex.
    #[serde(default)]
    pub text_color: Option<String>,
    /// Background box color as strict #RRGGBB hex; None = no box (BorderStyle 1).
    #[serde(default)]
    pub background_color: Option<String>,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_name: "Tahoma".to_string(),
            font_size: 28,
            outline: 2,
            bottom_margin: 32,
            preserve_ass_style: true,
            alignment: None,
            shadow: None,
            fonts_dir: None,
            text_color: None,
            background_color: None,
        }
    }
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConversionProgress {
    pub percent: f64,
    pub indeterminate: bool,
    pub out_time_seconds: f64,
    pub speed: String,
    /// Human-readable encoder actually in use, e.g. "NVENC (GPU)" or "libx264 (CPU)".
    pub encoder: String,
    pub state: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConversionFinished {
    pub output_path: String,
    pub state: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SizeEstimate {
    pub estimated_bytes: Option<u64>,
    pub min_bytes: Option<u64>,
    pub max_bytes: Option<u64>,
    pub disclaimer: String,
}
