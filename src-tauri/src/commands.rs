use crate::engine::{AppState, execute_conversion};
use crate::fonts::{FontDiscoveryResult, discover_system_fonts};
use crate::media::{check_tools_status, inspect_external_subtitle_path, probe_media_path};
use crate::models::{
    AudioSettings, ConversionRequest, ExternalSubtitleCheck, MediaInfo, OutputSettings,
    SizeEstimate, ToolStatus,
};
use crate::profiles::estimate_output_size as compute_size_estimate;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "protocol-asset")]
use tauri::Manager;
use tauri::{AppHandle, State};

struct BusyGuard<'a>(&'a AtomicBool);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
pub async fn check_tools() -> Result<ToolStatus, String> {
    tauri::async_runtime::spawn_blocking(check_tools_status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_persian_capabilities(
    state: State<'_, AppState>,
) -> Result<crate::capabilities::PersianRenderingCapabilities, String> {
    Ok(state.get_or_inspect_capabilities(true).await)
}

#[tauri::command]
pub async fn discover_fonts() -> Result<FontDiscoveryResult, String> {
    tauri::async_runtime::spawn_blocking(discover_system_fonts)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn probe_media(
    app: AppHandle,
    state: State<'_, AppState>,
    input_path: String,
) -> Result<MediaInfo, String> {
    let media =
        tauri::async_runtime::spawn_blocking(move || probe_media_path(&PathBuf::from(input_path)))
            .await
            .map_err(|e| e.to_string())??;

    #[cfg(feature = "protocol-asset")]
    {
        let _ = app.asset_protocol_scope().allow_file(&media.path);
    }
    #[cfg(not(feature = "protocol-asset"))]
    let _ = &app;

    if let Ok(mut guard) = state.last_probed_media.lock() {
        *guard = Some(media.clone());
    }

    Ok(media)
}

#[tauri::command]
pub async fn inspect_external_subtitle(
    subtitle_path: String,
) -> Result<ExternalSubtitleCheck, String> {
    tauri::async_runtime::spawn_blocking(move || {
        inspect_external_subtitle_path(&PathBuf::from(subtitle_path))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn estimate_output_size(
    state: State<'_, AppState>,
    input_path: String,
    output_settings: OutputSettings,
    audio_settings: AudioSettings,
) -> Result<SizeEstimate, String> {
    let cached = state
        .last_probed_media
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
        .filter(|m| m.path == input_path);

    if let Some(media) = cached {
        return Ok(compute_size_estimate(
            &media,
            &output_settings,
            &audio_settings,
        ));
    }

    tauri::async_runtime::spawn_blocking(move || {
        let media = probe_media_path(&PathBuf::from(input_path))?;
        Ok(compute_size_estimate(
            &media,
            &output_settings,
            &audio_settings,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn start_conversion(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ConversionRequest,
) -> Result<(), String> {
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("یک تبدیل دیگر در حال اجراست.".to_string());
    }
    let _busy_guard = BusyGuard(&state.busy);
    state.cancel_requested.store(false, Ordering::SeqCst);

    execute_conversion(&app, &state, request).await
}

#[tauri::command]
pub async fn cancel_conversion(state: State<'_, AppState>) -> Result<(), String> {
    state.cancel_active().await
}
