use crate::capabilities::{PersianRenderingCapabilities, inspect_persian_capabilities};
use crate::errors::classify_ffmpeg_error;
use crate::filter::build_subtitle_filter_with_options;
use crate::fonts::find_portable_fonts_dir;
use crate::fs_safety::{AtomicOutput, check_destination_disk_space, validate_conversion_paths};
use crate::media::{
    extract_embedded_subtitle_to_temp, inspect_external_subtitle_path, probe_media_path,
    tool_command_path,
};
use crate::models::{
    ConversionFinished, ConversionProgress, ConversionRequest, OutputContainer, SubtitleSource,
};
use crate::profiles::{ResolvedEncodingPlan, resolve_encoding_plan};
use crate::subtitle_encoding::{StagedSubtitle, prepare_working_subtitle};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

/// Maximum stderr bytes retained per FFmpeg conversion (tail ring buffer) to prevent OOM
/// on long encodes while preserving final error diagnostics.
pub const MAX_FFMPEG_STDERR_BYTES: usize = 256 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub child_killed: bool,
    pub child_exited: bool,
    pub removed_files: usize,
    pub failed_removals: usize,
}

#[derive(Default)]
pub struct AppState {
    pub child: Mutex<Option<Child>>,
    pub active_temp_path: StdMutex<Option<PathBuf>>,
    pub active_temp_subtitle_path: StdMutex<Option<PathBuf>>,
    pub active_extracted_subtitle_path: StdMutex<Option<PathBuf>>,
    pub cached_capabilities: Mutex<Option<PersianRenderingCapabilities>>,
    pub busy: AtomicBool,
    pub cancel_requested: AtomicBool,
}

impl AppState {
    /// Terminates any running FFmpeg process, waits for it to exit so file handles are
    /// released, and cleans up ONLY active temporary files (never touching user originals
    /// or final outputs).
    pub fn cleanup_on_exit(&self) {
        let report = self.cleanup_on_exit_report();
        if report.failed_removals > 0 {
            eprintln!(
                "SubHardener cleanup warning: {} temporary file(s) could not be removed on exit.",
                report.failed_removals
            );
        }
    }

    /// Performs exit cleanup with lock-contention retry and returns a structured report.
    pub fn cleanup_on_exit_report(&self) -> CleanupReport {
        self.cancel_requested.store(true, Ordering::SeqCst);
        let mut report = CleanupReport::default();

        // Retry acquiring the child mutex for up to 500ms so transient lock contention
        // during shutdown does not silently abandon process termination.
        let lock_deadline = Instant::now() + Duration::from_millis(500);
        let maybe_child = loop {
            match self.child.try_lock() {
                Ok(mut guard) => break guard.take(),
                Err(_) if Instant::now() < lock_deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break None,
            }
        };

        if let Some(mut child) = maybe_child {
            let _ = child.start_kill();
            report.child_killed = true;

            // Wait up to 2 seconds for the process to actually exit before deleting temp files.
            let wait_deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => {
                        report.child_exited = true;
                        break;
                    }
                    Ok(None) if Instant::now() < wait_deadline => {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    _ => break,
                }
            }
        }

        // Synchronous mutexes with poison recovery guarantee temp paths are never skipped.
        for slot in [
            &self.active_temp_path,
            &self.active_temp_subtitle_path,
            &self.active_extracted_subtitle_path,
        ] {
            let path = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(temp_path) = path {
                match std::fs::remove_file(&temp_path) {
                    Ok(()) => report.removed_files += 1,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => report.failed_removals += 1,
                }
            }
        }

        self.busy.store(false, Ordering::SeqCst);
        report
    }

    pub async fn get_or_inspect_capabilities(
        &self,
        force_refresh: bool,
    ) -> PersianRenderingCapabilities {
        if !force_refresh {
            let guard = self.cached_capabilities.lock().await;
            if let Some(ref cached) = *guard {
                return cached.clone();
            }
        }
        let fresh = tokio::task::spawn_blocking(inspect_persian_capabilities)
            .await
            .unwrap_or_else(|_| inspect_persian_capabilities());
        let mut guard = self.cached_capabilities.lock().await;
        *guard = Some(fresh.clone());
        fresh
    }

    pub async fn cancel_active(&self) -> Result<(), String> {
        self.cancel_requested.store(true, Ordering::SeqCst);
        let mut guard = self.child.lock().await;
        match guard.as_mut() {
            Some(child) => child
                .kill()
                .await
                .map_err(|e| format!("لغو فرایند ممکن نشد: {e}")),
            None => Err("فرایند فعالی برای لغو وجود ندارد.".to_string()),
        }
    }
}

/// Reads an async stream into a bounded tail buffer (at most `max_bytes`), draining
/// excess bytes without unbounded heap growth.
pub async fn read_async_bounded_tail<R: AsyncRead + Unpin>(
    mut reader: R,
    max_bytes: usize,
) -> String {
    let mut ring: VecDeque<u8> = VecDeque::with_capacity(max_bytes.min(64 * 1024));
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for &b in &chunk[..n] {
                    if max_bytes > 0 {
                        if ring.len() == max_bytes {
                            ring.pop_front();
                        }
                        ring.push_back(b);
                    }
                }
            }
        }
    }
    let bytes: Vec<u8> = ring.into_iter().collect();
    String::from_utf8_lossy(&bytes).to_string()
}

pub async fn execute_conversion(
    app: &AppHandle,
    state: &AppState,
    request: ConversionRequest,
) -> Result<(), String> {
    let output_path_str = request.output_path.clone();
    let app_for_progress = app.clone();
    let result = execute_conversion_with_progress(state, request, move |progress| {
        let _ = app_for_progress.emit("conversion-progress", progress);
    })
    .await;

    match &result {
        Ok(()) => {
            let _ = app.emit(
                "conversion-finished",
                ConversionFinished {
                    output_path: output_path_str,
                    state: "completed".to_string(),
                },
            );
        }
        Err(_) if state.cancel_requested.load(Ordering::SeqCst) => {
            let _ = app.emit(
                "conversion-finished",
                ConversionFinished {
                    output_path: output_path_str,
                    state: "cancelled".to_string(),
                },
            );
        }
        Err(_) => {}
    }

    result
}

/// Core conversion pipeline used both by Tauri commands and integration tests.
pub async fn execute_conversion_with_progress<F>(
    state: &AppState,
    mut request: ConversionRequest,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(ConversionProgress),
{
    let input = PathBuf::from(&request.input_path);
    let output = PathBuf::from(&request.output_path);
    validate_conversion_paths(&input, &output)?;

    if let Some(ext) = output.extension().and_then(|e| e.to_str())
        && let Some(ext_container) = OutputContainer::from_extension(ext)
    {
        request.output_settings.container = ext_container;
    }

    let caps = state.get_or_inspect_capabilities(false).await;
    if !caps.ffmpeg_available || !caps.subtitles_filter_available || !caps.libass_available {
        return Err(caps.summary_fa);
    }
    if caps.harfbuzz_available == Some(false) || caps.fribidi_available == Some(false) {
        return Err(caps.summary_fa);
    }

    // Use the exact FFmpeg executable path verified by capability inspection.
    let ffmpeg_bin = caps
        .ffmpeg_path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));

    let media = probe_media_path(&input)?;

    // Keep temporary extracted/normalized subtitle copies alive for the full duration of FFmpeg,
    // and register them in AppState so forced exit cleanup also removes them.
    let _extracted_subtitle_guard: Option<StagedSubtitle>;
    let _staged_subtitle_guard: Option<StagedSubtitle>;

    let (effective_subtitle_source, is_ass_or_ssa) = match &request.subtitle_source {
        SubtitleSource::Embedded { subtitle_index } => {
            let selected = media
                .subtitle_streams
                .get(*subtitle_index)
                .ok_or("ترک زیرنویس انتخاب‌شده در فایل وجود ندارد.")?;
            if !selected.supported {
                return Err(selected.unsupported_reason.clone().unwrap_or_else(|| {
                    "این ترک از نوع زیرنویس تصویری است و برای Burn-in متنی ابتدا به OCR نیاز دارد."
                        .to_string()
                }));
            }
            let is_ass = matches!(selected.codec.as_str(), "ass" | "ssa");
            if is_ass {
                // Native embedded ASS/SSA preserves container-attached fonts and scripts directly.
                _extracted_subtitle_guard = None;
                _staged_subtitle_guard = None;
                (request.subtitle_source.clone(), true)
            } else {
                // Extract embedded non-ASS text subtitle (e.g. MKV SubRip/WebVTT) to a temp file
                // without modifying the original MKV, then run full Persian RTL/BiDi normalization.
                let extracted =
                    extract_embedded_subtitle_to_temp(&ffmpeg_bin, &input, *subtitle_index)?;
                *state
                    .active_extracted_subtitle_path
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(extracted.path.clone());

                let (staged, enc_report) = prepare_working_subtitle(&extracted.path)?;
                let working_path = staged.path.to_string_lossy().to_string();
                if staged.is_temporary() {
                    *state
                        .active_temp_subtitle_path
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some(staged.path.clone());
                }
                _extracted_subtitle_guard = Some(extracted);
                _staged_subtitle_guard = Some(staged);
                (
                    SubtitleSource::External {
                        subtitle_path: working_path,
                    },
                    enc_report.is_ass_or_ssa,
                )
            }
        }
        SubtitleSource::External { subtitle_path } => {
            let orig_sub = Path::new(subtitle_path);
            let check = inspect_external_subtitle_path(orig_sub)?;
            if !check.supported {
                return Err(check.message);
            }
            let (staged, enc_report) = prepare_working_subtitle(orig_sub)?;
            let working_path = staged.path.to_string_lossy().to_string();
            if staged.is_temporary() {
                *state
                    .active_temp_subtitle_path
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(staged.path.clone());
            }
            _extracted_subtitle_guard = None;
            _staged_subtitle_guard = Some(staged);
            (
                SubtitleSource::External {
                    subtitle_path: working_path,
                },
                enc_report.is_ass_or_ssa,
            )
        }
    };

    if request.style.fonts_dir.is_none()
        && let Some(portable_fonts) = find_portable_fonts_dir()
    {
        request.style.fonts_dir = Some(portable_fonts.to_string_lossy().to_string());
    }

    let plan = resolve_encoding_plan(&media, &request.output_settings, &request.audio_settings)?;
    check_destination_disk_space(&output, media.size_bytes)?;

    let subtitle_filter = build_subtitle_filter_with_options(
        &input,
        &effective_subtitle_source,
        &request.style,
        is_ass_or_ssa,
    )?;

    let atomic_output = AtomicOutput::reserve(&output)?;
    let temp_output_path = atomic_output.temp_path().to_path_buf();
    *state
        .active_temp_path
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(temp_output_path.clone());

    let args = build_ffmpeg_args(&input, &temp_output_path, &subtitle_filter, &plan);

    let mut child = Command::from(tool_command_path(&ffmpeg_bin))
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("شروع FFmpeg ممکن نشد: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or("خروجی پیشرفت FFmpeg در دسترس نیست.")?;
    let stderr = child
        .stderr
        .take()
        .ok_or("گزارش خطای FFmpeg در دسترس نیست.")?;
    {
        let mut guard = state.child.lock().await;
        *guard = Some(child);
    }

    let stderr_task =
        tokio::spawn(async move { read_async_bounded_tail(stderr, MAX_FFMPEG_STDERR_BYTES).await });

    let indeterminate = !media.duration_known || media.duration_seconds <= 0.0;
    let mut lines = BufReader::new(stdout).lines();
    let mut speed = "—".to_string();
    let mut last_out_seconds = 0.0;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| format!("خواندن پیشرفت FFmpeg ناموفق بود: {e}"))?
    {
        if let Some(value) = line.strip_prefix("speed=") {
            speed = value.trim().to_string();
        }
        if let Some(microseconds) = parse_progress_microseconds(&line) {
            let seconds = microseconds / 1_000_000.0;
            last_out_seconds = seconds;
            let percent = if indeterminate {
                0.0
            } else {
                ((seconds / media.duration_seconds) * 100.0).clamp(0.0, 99.5)
            };
            on_progress(ConversionProgress {
                percent,
                indeterminate,
                out_time_seconds: seconds,
                speed: speed.clone(),
                state: "running".to_string(),
            });
        }
        if line.trim() == "progress=end" {
            on_progress(ConversionProgress {
                percent: 100.0,
                indeterminate: false,
                out_time_seconds: last_out_seconds,
                speed: speed.clone(),
                state: "finishing".to_string(),
            });
        }
    }

    let maybe_child = state.child.lock().await.take();
    let status = match maybe_child {
        Some(mut child) => child
            .wait()
            .await
            .map_err(|e| format!("خطا هنگام انتظار برای FFmpeg: {e}"))?,
        None => {
            drop(atomic_output);
            clear_active_temps(state);
            return Err("فرایند تبدیل پیش از پایان از دست رفت.".to_string());
        }
    };
    let stderr_text = stderr_task.await.unwrap_or_default();

    if !status.success() {
        let was_cancelled = state.cancel_requested.load(Ordering::SeqCst);
        drop(atomic_output);
        clear_active_temps(state);

        if was_cancelled {
            return Err("تبدیل توسط کاربر لغو شد.".to_string());
        }

        let mut sensitive_paths: Vec<&Path> = vec![
            input.as_path(),
            output.as_path(),
            temp_output_path.as_path(),
        ];
        let external_sub_path = match &request.subtitle_source {
            SubtitleSource::External { subtitle_path } => Some(PathBuf::from(subtitle_path)),
            SubtitleSource::Embedded { .. } => None,
        };
        if let Some(ref ext_p) = external_sub_path {
            sensitive_paths.push(ext_p.as_path());
        }

        let classified = classify_ffmpeg_error(&stderr_text, &sensitive_paths);
        return Err(classified.to_user_string());
    }

    atomic_output.commit()?;
    clear_active_temps(state);

    on_progress(ConversionProgress {
        percent: 100.0,
        indeterminate: false,
        out_time_seconds: if media.duration_known {
            media.duration_seconds
        } else {
            last_out_seconds
        },
        speed,
        state: "completed".to_string(),
    });
    Ok(())
}

pub fn build_ffmpeg_args(
    input: &Path,
    temp_output: &Path,
    subtitle_filter: &str,
    plan: &ResolvedEncodingPlan,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(), // Writes strictly to our newly reserved unique temp file.
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-map".into(),
        "0:v:0".into(),
    ];

    for audio in &plan.audio_plans {
        args.push("-map".into());
        args.push(format!("0:a:{}", audio.audio_index));
    }

    args.extend([
        "-map_metadata".into(),
        "0".into(),
        "-map_chapters".into(),
        "0".into(),
        "-vf".into(),
        subtitle_filter.to_string(),
        "-c:v".into(),
        "libx264".into(),
        "-profile:v".into(),
        plan.h264_profile.to_string(),
        "-preset".into(),
        plan.preset.as_ffmpeg_str().to_string(),
        "-crf".into(),
        plan.crf.to_string(),
        "-pix_fmt".into(),
        "yuv420p".into(),
    ]);

    if let Some(level) = plan.h264_level {
        args.extend(["-level:v".into(), level.to_string()]);
    }
    if let (Some(maxrate), Some(bufsize)) = (plan.maxrate_kbps, plan.bufsize_kbps) {
        args.extend([
            "-maxrate".into(),
            format!("{maxrate}k"),
            "-bufsize".into(),
            format!("{bufsize}k"),
        ]);
    }

    for (out_idx, audio) in plan.audio_plans.iter().enumerate() {
        if audio.copy {
            args.extend([format!("-c:a:{out_idx}"), "copy".into()]);
        } else {
            let kbps = audio.bitrate_kbps.unwrap_or(192);
            args.extend([
                format!("-c:a:{out_idx}"),
                "aac".into(),
                format!("-b:a:{out_idx}"),
                format!("{kbps}k"),
                format!("-profile:a:{out_idx}"),
                "aac_low".into(),
            ]);
            if audio.downmix_stereo {
                args.extend([format!("-ac:a:{out_idx}"), "2".into()]);
            }
        }
    }

    if plan.container == OutputContainer::Mp4 {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.extend([
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        temp_output.to_string_lossy().to_string(),
    ]);

    args
}

fn clear_active_temps(state: &AppState) {
    *state
        .active_temp_path
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *state
        .active_temp_subtitle_path
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    *state
        .active_extracted_subtitle_path
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn parse_progress_microseconds(line: &str) -> Option<f64> {
    let raw = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?;
    let parsed = raw.trim().parse::<f64>().ok()?;
    if parsed.is_finite() && parsed >= 0.0 {
        Some(parsed)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::sync::Arc;

    #[test]
    fn progress_microseconds_parses_valid_and_ignores_na() {
        assert_eq!(
            parse_progress_microseconds("out_time_us=1500000"),
            Some(1_500_000.0)
        );
        assert_eq!(
            parse_progress_microseconds("out_time_ms=2500000"),
            Some(2_500_000.0)
        );
        assert_eq!(parse_progress_microseconds("out_time_ms=N/A"), None);
        assert_eq!(parse_progress_microseconds("out_time_us=-5"), None);
        assert_eq!(parse_progress_microseconds("speed=1.2x"), None);
    }

    #[tokio::test]
    async fn bounded_async_tail_caps_memory_and_keeps_final_diagnostics() {
        let mut payload = vec![b'X'; 4096];
        payload.extend_from_slice(b"FINAL_FFMPEG_ERROR");
        let tail = read_async_bounded_tail(&payload[..], 128).await;
        assert_eq!(tail.len(), 128);
        assert!(tail.ends_with("FINAL_FFMPEG_ERROR"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cleanup_on_exit_retries_under_lock_contention_kills_child_and_removes_temps() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "subhardener-cleanup-contention-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let temp_vid = dir.join("temp.mp4");
        let temp_sub = dir.join("temp.srt");
        std::fs::write(&temp_vid, b"tmp").unwrap();
        std::fs::write(&temp_sub, b"sub").unwrap();

        let state = Arc::new(AppState::default());
        let child = Command::new("sleep").arg("10").spawn().unwrap();
        *state.child.lock().await = Some(child);
        *state.active_temp_path.lock().unwrap() = Some(temp_vid.clone());
        *state.active_temp_subtitle_path.lock().unwrap() = Some(temp_sub.clone());

        // Hold the child lock briefly on a background task to simulate shutdown contention.
        let state_holder = Arc::clone(&state);
        let holder = tokio::spawn(async move {
            let _guard = state_holder.child.lock().await;
            tokio::time::sleep(Duration::from_millis(80)).await;
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        let state_cleanup = Arc::clone(&state);
        let report = tokio::task::spawn_blocking(move || state_cleanup.cleanup_on_exit_report())
            .await
            .unwrap();
        holder.await.unwrap();

        assert!(
            report.child_killed,
            "child must be killed despite contention"
        );
        assert!(report.child_exited, "child termination must be awaited");
        assert_eq!(report.removed_files, 2);
        assert_eq!(report.failed_removals, 0);
        assert!(!temp_vid.exists());
        assert!(!temp_sub.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
