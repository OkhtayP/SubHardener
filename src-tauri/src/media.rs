use crate::fs_safety::validate_path_safety;
use crate::models::{AudioStream, ExternalSubtitleCheck, MediaInfo, SubtitleStream, ToolStatus};
use crate::subtitle_encoding::{DetectedEncoding, StagedSubtitle, analyze_subtitle_file};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, ExitStatus, Stdio as StdStdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_CMD_STDOUT_CAP: usize = 4 * 1024 * 1024; // 4 MiB
pub const DEFAULT_CMD_STDERR_CAP: usize = 1024 * 1024; // 1 MiB
pub const VERSION_CMD_TIMEOUT: Duration = Duration::from_secs(5);
pub const FFPROBE_TIMEOUT: Duration = Duration::from_secs(15);
pub const SUBTITLE_EXTRACT_TIMEOUT: Duration = Duration::from_secs(30);

/// Bounded result of executing a subprocess with timeout and output memory caps.
#[derive(Debug)]
pub struct BoundedCommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Resolves an executable name to an absolute path, preferring the copy
/// bundled with the installer and falling back to `PATH` (Windows `PATHEXT`)
/// so capability checks and conversion invocations always use the exact same binary.
pub fn resolve_executable_path(program: &str) -> Option<PathBuf> {
    let direct = Path::new(program);
    if direct.components().count() > 1 {
        #[cfg(windows)]
        {
            let ext = direct.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("exe") {
                return None;
            }
        }
        return direct.is_file().then(|| {
            direct
                .canonicalize()
                .unwrap_or_else(|_| direct.to_path_buf())
        });
    }

    // Prefer the FFmpeg binaries bundled with the installer
    // (src-tauri/resources/ffmpeg/, populated by the Windows build workflow)
    // over whatever happens to be on PATH. Tauri places bundle resources
    // next to the executable on Windows, either directly or under a
    // resources/ subfolder depending on the installer, so check both.
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let file_name = if cfg!(windows) && direct.extension().is_none() {
            format!("{program}.exe")
        } else {
            program.to_string()
        };
        for candidate in [
            exe_dir.join("resources").join("ffmpeg").join(&file_name),
            exe_dir.join("ffmpeg").join(&file_name),
            exe_dir.join("resources").join(&file_name),
            exe_dir.join(&file_name),
        ] {
            if candidate.is_file() {
                return Some(candidate.canonicalize().unwrap_or(candidate));
            }
        }
    }

    let path_var = std::env::var_os("PATH")?;
    // Security: on Windows only real .exe binaries are trusted. Batch/script
    // shims (.bat/.cmd/.ps1) earlier in PATH must never be executed.
    #[cfg(windows)]
    let exts: Vec<String> = vec![".exe".to_string()];

    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(program);
        #[cfg(not(windows))]
        if candidate.is_file() {
            return Some(candidate.canonicalize().unwrap_or(candidate));
        }
        #[cfg(windows)]
        if candidate.is_file()
            && candidate
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            return Some(candidate.canonicalize().unwrap_or(candidate));
        }
        #[cfg(windows)]
        {
            if direct.extension().is_none() {
                for ext in &exts {
                    let with_ext = dir.join(format!("{program}{ext}"));
                    if with_ext.is_file() {
                        return Some(with_ext.canonicalize().unwrap_or(with_ext));
                    }
                }
            }
        }
    }
    None
}

pub fn check_tools_status() -> ToolStatus {
    let ffmpeg = command_version("ffmpeg");
    let ffprobe = command_version("ffprobe");
    let ffmpeg_available = ffmpeg.is_some();
    let ffprobe_available = ffprobe.is_some();

    let message = match (ffmpeg_available, ffprobe_available) {
        (true, true) => "FFmpeg و FFprobe آماده‌اند.".to_string(),
        (false, false) => "FFmpeg و FFprobe در PATH پیدا نشدند.".to_string(),
        (false, true) => "FFprobe موجود است، اما FFmpeg پیدا نشد.".to_string(),
        (true, false) => "FFmpeg موجود است، اما FFprobe پیدا نشد.".to_string(),
    };

    ToolStatus {
        ffmpeg_available,
        ffmpeg_version: ffmpeg,
        ffprobe_available,
        ffprobe_version: ffprobe,
        message,
    }
}

pub fn is_text_subtitle_codec(codec: &str) -> bool {
    matches!(
        codec,
        "subrip"
            | "ass"
            | "ssa"
            | "webvtt"
            | "mov_text"
            | "text"
            | "microdvd"
            | "sami"
            | "realtext"
    )
}

pub fn classify_subtitle_codec(codec: &str) -> (&'static str, bool, Option<String>) {
    if is_text_subtitle_codec(codec) {
        return ("text", true, None);
    }
    match codec {
        "hdmv_pgs_subtitle" => (
            "bitmap_pgs",
            false,
            Some("زیرنویس تصویری PGS (بلوری) قابل چسباندن متنی نیست و ابتدا به OCR نیاز دارد.".to_string()),
        ),
        "dvd_subtitle" => (
            "bitmap_vobsub",
            false,
            Some("زیرنویس تصویری VobSub (DVD) قابل چسباندن متنی نیست و ابتدا به OCR نیاز دارد.".to_string()),
        ),
        "dvb_subtitle" | "xsub" => (
            "bitmap",
            false,
            Some("این ترک از نوع زیرنویس تصویری است و برای Burn-in متنی ابتدا باید با OCR به SRT تبدیل شود.".to_string()),
        ),
        _ => (
            "unsupported",
            false,
            Some(format!("کدک زیرنویس '{codec}' به‌عنوان زیرنویس متنی قابل Burn-in پشتیبانی نمی‌شود.")),
        ),
    }
}

fn unsupported_subtitle_check(
    path: String,
    format_label: &str,
    is_bitmap: bool,
    message: String,
    warnings: Vec<String>,
) -> ExternalSubtitleCheck {
    ExternalSubtitleCheck {
        path,
        format_label: format_label.to_string(),
        is_bitmap,
        supported: false,
        message,
        detected_encoding: None,
        encoding_confidence: None,
        needs_normalization: false,
        is_ass_or_ssa: false,
        has_custom_styles: false,
        style_count: 0,
        has_override_tags: false,
        referenced_fonts: Vec::new(),
        warnings,
    }
}

/// Inspects an external subtitle file, detects bitmap formats (PGS `.sup`, VobSub `.idx`/`.sub`),
/// identifies text encoding (UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1256), and extracts ASS/SSA metadata.
pub fn inspect_external_subtitle_path(path: &Path) -> Result<ExternalSubtitleCheck, String> {
    validate_path_safety(path, "زیرنویس خارجی")?;
    if !path.is_file() {
        return Err("فایل زیرنویس خارجی پیدا نشد یا قابل خواندن نیست.".to_string());
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let path_str = path.to_string_lossy().to_string();

    if ext == "idx" {
        return Ok(unsupported_subtitle_check(
            path_str,
            "VobSub (IDX/SUB)",
            true,
            "فایل IDX/SUB از نوع زیرنویس تصویری VobSub است و قابل Burn-in متنی نیست؛ ابتدا با ابزار OCR (مانند Subtitle Edit) به SRT تبدیل کن.".to_string(),
            Vec::new(),
        ));
    }

    if ext == "sup" {
        return Ok(unsupported_subtitle_check(
            path_str,
            "PGS (SUP)",
            true,
            "فایل SUP از نوع زیرنویس تصویری PGS (بلوری) است و قابل Burn-in متنی نیست؛ ابتدا به OCR نیاز دارد.".to_string(),
            Vec::new(),
        ));
    }

    let mut header = [0u8; 512];
    let bytes_read = File::open(path)
        .and_then(|mut f| f.read(&mut header))
        .map_err(|e| format!("خواندن فایل زیرنویس ممکن نشد: {e}"))?;
    let sample = &header[..bytes_read];

    if bytes_read == 0 {
        return Ok(unsupported_subtitle_check(
            path_str,
            &ext.to_ascii_uppercase(),
            false,
            "فایل زیرنویس خالی است.".to_string(),
            Vec::new(),
        ));
    }

    let has_paired_idx = ext == "sub" && path.with_extension("idx").is_file();
    let looks_vobsub_mpeg = sample.len() >= 4 && sample[0..4] == [0x00, 0x00, 0x01, 0xBA];
    let looks_pgs_magic = sample.len() >= 2 && &sample[0..2] == b"PG";
    let looks_vobsub_idx_text = sample
        .windows(b"VobSub".len())
        .any(|w| w.eq_ignore_ascii_case(b"VobSub"));

    if has_paired_idx || looks_vobsub_mpeg || looks_vobsub_idx_text {
        return Ok(unsupported_subtitle_check(
            path_str,
            "VobSub (IDX/SUB)",
            true,
            "این فایل SUB از نوع زیرنویس تصویری VobSub (جفت IDX/SUB) است و قابل Burn-in متنی نیست؛ ابتدا با OCR به SRT تبدیل کن.".to_string(),
            Vec::new(),
        ));
    }

    if looks_pgs_magic && ext != "srt" && ext != "ass" && ext != "ssa" && ext != "vtt" {
        return Ok(unsupported_subtitle_check(
            path_str,
            "PGS (SUP)",
            true,
            "این فایل از نوع زیرنویس تصویری PGS است و برای Burn-in متنی ابتدا به OCR نیاز دارد."
                .to_string(),
            Vec::new(),
        ));
    }

    let enc_report = analyze_subtitle_file(path)?;

    if enc_report.encoding == DetectedEncoding::Unknown {
        if sample.contains(&0x00) {
            return Ok(unsupported_subtitle_check(
                path_str,
                "Binary",
                true,
                "این فایل متنی نیست (احتمالاً زیرنویس تصویری یا فایل خراب است) و قابل Burn-in متنی نیست.".to_string(),
                enc_report.warnings,
            ));
        }
        let msg = enc_report.warnings.first().cloned().unwrap_or_else(|| {
            "انکدینگ فایل زیرنویس به‌طور مطمئن شناسایی نشد؛ برای جلوگیری از خراب شدن حروف فارسی آن را با UTF-8 ذخیره کن.".to_string()
        });
        return Ok(ExternalSubtitleCheck {
            path: path_str,
            format_label: ext.to_ascii_uppercase(),
            is_bitmap: false,
            supported: false,
            message: msg,
            detected_encoding: Some(enc_report.encoding.label().to_string()),
            encoding_confidence: Some(enc_report.confidence.to_string()),
            needs_normalization: false,
            is_ass_or_ssa: enc_report.is_ass_or_ssa,
            has_custom_styles: false,
            style_count: 0,
            has_override_tags: false,
            referenced_fonts: Vec::new(),
            warnings: enc_report.warnings,
        });
    }

    let format_label = match ext.as_str() {
        "srt" => "SRT",
        "ass" => "ASS",
        "ssa" => "SSA",
        "vtt" => "WebVTT",
        "sub" => "MicroDVD (Text SUB)",
        _ if enc_report.is_ass_or_ssa => "ASS/SSA",
        _ => "Subtitle",
    }
    .to_string();

    let message = if enc_report.encoding.needs_normalization() {
        format!(
            "زیرنویس {} معتبر با انکدینگ {} شناسایی شد (هنگام تبدیل روی نسخه موقت به UTF-8 تبدیل می‌شود).",
            format_label,
            enc_report.encoding.label()
        )
    } else if enc_report.is_ass_or_ssa && enc_report.has_custom_styles {
        format!(
            "زیرنویس {} معتبر ({}) با {} استایل داخلی آماده است.",
            format_label,
            enc_report.encoding.label(),
            enc_report.style_count
        )
    } else {
        format!(
            "زیرنویس {} معتبر ({}) برای Burn-in آماده است.",
            format_label,
            enc_report.encoding.label()
        )
    };

    Ok(ExternalSubtitleCheck {
        path: path_str,
        format_label,
        is_bitmap: false,
        supported: true,
        message,
        detected_encoding: Some(enc_report.encoding.label().to_string()),
        encoding_confidence: Some(enc_report.confidence.to_string()),
        needs_normalization: enc_report.encoding.needs_normalization(),
        is_ass_or_ssa: enc_report.is_ass_or_ssa,
        has_custom_styles: enc_report.has_custom_styles,
        style_count: enc_report.style_count,
        has_override_tags: enc_report.has_override_tags,
        referenced_fonts: enc_report.referenced_fonts,
        warnings: enc_report.warnings,
    })
}

/// Creates a tool process without flashing a console window on Windows.
pub fn tool_command(program: &str) -> StdCommand {
    // Resolve through the .exe-only resolver so bundled/PATH tools get
    // batch-shim protection. On Windows, never fall back to a bare program
    // name because CreateProcessW/SearchPathW searches the current working directory.
    match resolve_executable_path(program) {
        Some(path) => tool_command_path(&path),
        None => {
            #[cfg(windows)]
            {
                tool_command_path(Path::new("__subhardener_unresolved_executable__.exe"))
            }
            #[cfg(not(windows))]
            {
                tool_command_path(Path::new(program))
            }
        }
    }
}

/// Creates a tool process from an explicit executable path without flashing a console window on Windows.
pub fn tool_command_path(program: &Path) -> StdCommand {
    #[allow(unused_mut)]
    let mut command = StdCommand::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn read_pipe_bounded<R: Read>(mut reader: R, cap: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < cap {
                    let take = (cap - out.len()).min(n);
                    out.extend_from_slice(&chunk[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (out, truncated)
}

/// Executes a child command with a hard wall-clock timeout and strict stdout/stderr memory caps.
/// Excess output beyond the cap is drained without storing so the child never deadlocks on full pipes.
pub fn run_command_with_limits(
    mut command: StdCommand,
    timeout: Duration,
    max_stdout_bytes: usize,
    max_stderr_bytes: usize,
) -> Result<BoundedCommandOutput, String> {
    let mut child = command
        .stdout(StdStdio::piped())
        .stderr(StdStdio::piped())
        .spawn()
        .map_err(|e| format!("اجرای فرمان سیستمی ممکن نشد: {e}"))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_handle = std::thread::spawn(move || match stdout_pipe {
        Some(out) => read_pipe_bounded(out, max_stdout_bytes),
        None => (Vec::new(), false),
    });
    let stderr_handle = std::thread::spawn(move || match stderr_pipe {
        Some(err) => read_pipe_bounded(err, max_stderr_bytes),
        None => (Vec::new(), false),
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err("زمان مجاز اجرای ابزار سیستمی به پایان رسید (timeout).".to_string());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("خطا هنگام انتظار برای ابزار سیستمی: {e}"));
            }
        }
    };

    let (stdout, stdout_truncated) = stdout_handle.join().unwrap_or_default();
    let (stderr, stderr_truncated) = stderr_handle.join().unwrap_or_default();
    Ok(BoundedCommandOutput {
        status,
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

/// Executes a child command with a hard wall-clock timeout and default output caps (4 MiB stdout / 1 MiB stderr).
pub fn run_command_with_timeout(
    command: StdCommand,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let bounded = run_command_with_limits(
        command,
        timeout,
        DEFAULT_CMD_STDOUT_CAP,
        DEFAULT_CMD_STDERR_CAP,
    )?;
    Ok(std::process::Output {
        status: bounded.status,
        stdout: bounded.stdout,
        stderr: bounded.stderr,
    })
}

pub fn command_version(program: &str) -> Option<String> {
    let resolved = resolve_executable_path(program)?;
    command_version_at(&resolved)
}

pub fn command_version_at(executable: &Path) -> Option<String> {
    let mut cmd = tool_command_path(executable);
    cmd.arg("-version");
    let output = run_command_with_limits(cmd, VERSION_CMD_TIMEOUT, 256 * 1024, 64 * 1024).ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn ffmpeg_has_subtitles_filter() -> Result<bool, String> {
    let ffmpeg_bin =
        resolve_executable_path("ffmpeg").ok_or_else(|| "FFmpeg در سیستم پیدا نشد.".to_string())?;
    let mut cmd = tool_command_path(&ffmpeg_bin);
    cmd.args(["-hide_banner", "-filters"]);
    let filters = run_command_with_limits(cmd, VERSION_CMD_TIMEOUT, 1024 * 1024, 128 * 1024)?;
    if !filters.status.success() {
        return Err("دریافت فهرست فیلترهای FFmpeg ناموفق بود.".to_string());
    }
    let filter_text = String::from_utf8_lossy(&filters.stdout);
    Ok(crate::capabilities::has_ffmpeg_filter(
        &filter_text,
        "subtitles",
    ))
}

/// Extracts an embedded non-ASS text subtitle stream (e.g. MKV SubRip/WebVTT) to a unique
/// temporary UTF-8 `.srt` file without modifying the original container, so it can receive
/// the exact same Persian RTL/BiDi normalization as external SRT/VTT files.
pub fn extract_embedded_subtitle_to_temp(
    ffmpeg_bin: &Path,
    input: &Path,
    subtitle_index: usize,
) -> Result<StagedSubtitle, String> {
    let temp_dir = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let mut temp_path = None;
    for attempt in 0..32u32 {
        let candidate = temp_dir.join(format!("subhardener-embedded-{pid}-{nanos}-{attempt}.srt"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => {
                temp_path = Some(candidate);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "ساخت فایل موقت برای استخراج زیرنویس داخلی ممکن نشد: {e}"
                ));
            }
        }
    }
    let temp_path = temp_path
        .ok_or_else(|| "ساخت نام یکتا برای استخراج زیرنویس داخلی ناموفق بود.".to_string())?;
    let guard = StagedSubtitle::temporary(temp_path.clone());

    let mut cmd = tool_command_path(ffmpeg_bin);
    cmd.args(["-hide_banner", "-y", "-v", "error", "-i"])
        .arg(input)
        .args(["-map", &format!("0:s:{subtitle_index}"), "-c:s", "srt"])
        .arg(&temp_path);

    let output = run_command_with_limits(cmd, SUBTITLE_EXTRACT_TIMEOUT, 64 * 1024, 256 * 1024)?;
    if !output.status.success() {
        let err_msg = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "استخراج زیرنویس داخلی برای نرمال‌سازی فارسی ناموفق بود: {}",
            err_msg.trim()
        ));
    }

    Ok(guard)
}

fn parse_rational_fps(raw: Option<&str>) -> Option<f64> {
    let text = raw?.trim();
    if let Some((num, den)) = text.split_once('/') {
        let n = num.parse::<f64>().ok()?;
        let d = den.parse::<f64>().ok()?;
        if d > 0.0 && n > 0.0 {
            let val = n / d;
            if val.is_finite() && val <= 240.0 {
                return Some(val);
            }
        }
    } else if let Ok(v) = text.parse::<f64>()
        && v.is_finite()
        && v > 0.0
        && v <= 240.0
    {
        return Some(v);
    }
    None
}

fn parse_hms_duration(raw: &str) -> Option<f64> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h = parts[0].parse::<f64>().ok()?;
    let m = parts[1].parse::<f64>().ok()?;
    let s = parts[2].parse::<f64>().ok()?;
    let total = h * 3600.0 + m * 60.0 + s;
    if total.is_finite() && total > 0.0 {
        Some(total)
    } else {
        None
    }
}

fn extract_rotation(stream: &Value) -> i32 {
    if let Some(side_data) = stream["side_data_list"].as_array() {
        for item in side_data {
            if let Some(rot) = item["rotation"].as_i64() {
                return rot as i32;
            }
        }
    }
    if let Some(rot_str) = stream["tags"]["rotate"].as_str()
        && let Ok(rot) = rot_str.trim().parse::<i32>()
    {
        return rot;
    }
    0
}

pub fn probe_media_path(path: &Path) -> Result<MediaInfo, String> {
    validate_path_safety(path, "ویدئو")?;
    if !path.is_file() {
        return Err("فایل ویدئو پیدا نشد یا قابل خواندن نیست.".to_string());
    }

    let ffprobe_bin = resolve_executable_path("ffprobe").ok_or_else(|| {
        "FFprobe در PATH پیدا نشد؛ مطمئن شو FFmpeg و FFprobe نصب هستند.".to_string()
    })?;

    let canonical_input = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut cmd = tool_command_path(&ffprobe_bin);
    cmd.args([
        "-v",
        "error",
        "-show_format",
        "-show_streams",
        "-of",
        "json",
        "-i",
    ])
    .arg(&canonical_input);

    let output = run_command_with_limits(cmd, FFPROBE_TIMEOUT, 8 * 1024 * 1024, 512 * 1024)
        .map_err(|e| format!("اجرای FFprobe ناموفق بود: {e}"))?;

    if !output.status.success() {
        return Err(format!(
            "FFprobe نتوانست فایل را تحلیل کند (احتمالاً فایل خراب یا ناقص است): {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if output.stdout_truncated {
        return Err("خروجی متادیتای FFprobe بیش از حد مجاز (8 مگابایت) بود.".to_string());
    }

    let root: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("پاسخ FFprobe معتبر نیست: {e}"))?;
    let streams = root["streams"]
        .as_array()
        .ok_or("هیچ اطلاعات جریانی از فایل دریافت نشد.")?;
    let format = &root["format"];

    let mut duration_seconds = format["duration"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(0.0);

    let size_bytes = format["size"]
        .as_str()
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| std::fs::metadata(path).ok().map(|m| m.len()));
    let bit_rate = format["bit_rate"]
        .as_str()
        .and_then(|v| v.parse::<u64>().ok());
    let format_name = format["format_name"]
        .as_str()
        .unwrap_or("unknown")
        .to_string();

    let mut video_codec = None;
    let mut video_global_index = None;
    let mut width = None;
    let mut height = None;
    let mut fps = None;
    let mut sample_aspect_ratio = None;
    let mut display_aspect_ratio = None;
    let mut rotation = 0;
    let mut audio_streams = Vec::new();
    let mut subtitle_streams = Vec::new();

    for stream in streams {
        let global_index = stream["index"].as_u64().unwrap_or(0) as u32;
        let codec = stream["codec_name"]
            .as_str()
            .unwrap_or("unknown")
            .to_string();
        let language = stream["tags"]["language"].as_str().map(str::to_string);
        let title = stream["tags"]["title"].as_str().map(str::to_string);

        if duration_seconds <= 0.0 {
            if let Some(sd) = stream["duration"]
                .as_str()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|d| d.is_finite() && *d > 0.0)
            {
                duration_seconds = sd;
            } else if let Some(tag_dur) = stream["tags"]["DURATION"]
                .as_str()
                .and_then(parse_hms_duration)
            {
                duration_seconds = tag_dur;
            }
        }

        match stream["codec_type"].as_str().unwrap_or("") {
            "video" if video_codec.is_none() => {
                if stream["disposition"]["attached_pic"].as_i64() == Some(1) {
                    continue;
                }
                video_codec = Some(codec);
                video_global_index = Some(global_index);
                width = stream["width"].as_u64().map(|v| v as u32);
                height = stream["height"].as_u64().map(|v| v as u32);
                fps = parse_rational_fps(stream["avg_frame_rate"].as_str())
                    .or_else(|| parse_rational_fps(stream["r_frame_rate"].as_str()));
                sample_aspect_ratio = stream["sample_aspect_ratio"]
                    .as_str()
                    .filter(|s| *s != "0:1" && !s.is_empty())
                    .map(str::to_string);
                display_aspect_ratio = stream["display_aspect_ratio"]
                    .as_str()
                    .filter(|s| *s != "0:1" && !s.is_empty())
                    .map(str::to_string);
                rotation = extract_rotation(stream);
            }
            "audio" => {
                let channels = stream["channels"].as_u64().map(|v| v as u32);
                let channel_layout = stream["channel_layout"].as_str().map(str::to_string);
                let sample_rate = stream["sample_rate"]
                    .as_str()
                    .and_then(|v| v.parse::<u32>().ok());
                let audio_bit_rate = stream["bit_rate"]
                    .as_str()
                    .and_then(|v| v.parse::<u64>().ok());
                let is_default = stream["disposition"]["default"].as_i64() == Some(1);
                audio_streams.push(AudioStream {
                    audio_index: audio_streams.len(),
                    global_index,
                    codec,
                    channels,
                    channel_layout,
                    sample_rate,
                    bit_rate: audio_bit_rate,
                    language,
                    title,
                    is_default,
                });
            }
            "subtitle" => {
                let (subtitle_kind, supported, unsupported_reason) =
                    classify_subtitle_codec(&codec);
                subtitle_streams.push(SubtitleStream {
                    subtitle_index: subtitle_streams.len(),
                    global_index,
                    codec,
                    subtitle_kind: subtitle_kind.to_string(),
                    language,
                    title,
                    supported,
                    unsupported_reason,
                });
            }
            _ => {}
        }
    }

    if video_codec.is_none() {
        return Err("هیچ ترک ویدئویی معتبری در این فایل پیدا نشد.".to_string());
    }

    let file_name = path
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("video")
        .to_string();
    let duration_known = duration_seconds > 0.0;

    Ok(MediaInfo {
        path: path.to_string_lossy().to_string(),
        file_name,
        format_name,
        duration_seconds,
        duration_known,
        size_bytes,
        bit_rate,
        video_codec,
        video_global_index,
        width,
        height,
        fps,
        sample_aspect_ratio,
        display_aspect_ratio,
        rotation,
        audio_streams,
        subtitle_streams,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bitmap_subtitles_are_marked_unsupported_with_reason() {
        let (kind, supported, reason) = classify_subtitle_codec("hdmv_pgs_subtitle");
        assert_eq!(kind, "bitmap_pgs");
        assert!(!supported);
        assert!(reason.unwrap().contains("OCR"));

        let (kind2, supported2, reason2) = classify_subtitle_codec("dvd_subtitle");
        assert_eq!(kind2, "bitmap_vobsub");
        assert!(!supported2);
        assert!(reason2.unwrap().contains("VobSub"));

        assert!(is_text_subtitle_codec("subrip"));
        assert!(is_text_subtitle_codec("ass"));
        assert!(is_text_subtitle_codec("ssa"));
        assert!(is_text_subtitle_codec("webvtt"));
    }

    #[test]
    fn external_bitmap_subtitles_idx_sub_and_sup_are_rejected() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "subhardener-sub-check-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();

        let idx = dir.join("movie.idx");
        let sub = dir.join("movie.sub");
        let sup = dir.join("bluray.sup");
        let srt = dir.join("persian.srt");
        fs::write(&idx, b"# VobSub index file, v7\n").unwrap();
        fs::write(&sub, b"\x00\x00\x01\xBAbinaryvobsub").unwrap();
        fs::write(&sup, b"PG\x00\x00\x00\x00").unwrap();
        fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nسلام\n").unwrap();

        let r_idx = inspect_external_subtitle_path(&idx).unwrap();
        assert!(r_idx.is_bitmap && !r_idx.supported);

        let r_sub = inspect_external_subtitle_path(&sub).unwrap();
        assert!(r_sub.is_bitmap && !r_sub.supported);

        let r_sup = inspect_external_subtitle_path(&sup).unwrap();
        assert!(r_sup.is_bitmap && !r_sup.supported);

        let r_srt = inspect_external_subtitle_path(&srt).unwrap();
        assert!(!r_srt.is_bitmap && r_srt.supported);
        assert_eq!(r_srt.detected_encoding.as_deref(), Some("UTF-8"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rational_fps_and_hms_duration_parse_accurately() {
        let fps = parse_rational_fps(Some("24000/1001")).unwrap();
        assert!((fps - 23.976).abs() < 0.01);
        assert_eq!(parse_hms_duration("02:15:30.500"), Some(8130.5));
    }

    #[cfg(unix)]
    #[test]
    fn subprocess_limits_enforce_timeout_output_cap_and_nonzero_exit() {
        // 1. Timeout kills hanging process promptly
        let mut sleep_cmd = StdCommand::new("sh");
        sleep_cmd.args(["-c", "sleep 5"]);
        let err = run_command_with_limits(sleep_cmd, Duration::from_millis(150), 1024, 1024)
            .expect_err("hanging command must time out");
        assert!(err.contains("timeout"));

        // 2. Oversized stdout (1 MiB) capped to 4 KiB without blocking child
        let mut big_cmd = StdCommand::new("sh");
        big_cmd.args(["-c", "head -c 262144 /dev/zero | tr '\\0' 'A'"]);
        let out = run_command_with_limits(big_cmd, Duration::from_secs(5), 4096, 1024)
            .expect("oversized stdout must be drained and capped");
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 4096);
        assert!(out.stdout_truncated);

        // 3. Non-zero exit status is faithfully reported
        let mut fail_cmd = StdCommand::new("sh");
        fail_cmd.args(["-c", "echo fail-msg >&2; exit 42"]);
        let out_fail = run_command_with_limits(fail_cmd, Duration::from_secs(5), 1024, 1024)
            .expect("non-zero command should return Output with failing status");
        assert!(!out_fail.status.success());
        assert_eq!(out_fail.status.code(), Some(42));
        assert!(String::from_utf8_lossy(&out_fail.stderr).contains("fail-msg"));
    }
}
