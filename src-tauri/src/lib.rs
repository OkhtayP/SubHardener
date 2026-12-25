pub mod capabilities;
pub mod commands;
pub mod encoder;
pub mod engine;
pub mod errors;
pub mod filter;
pub mod fonts;
pub mod fs_safety;
pub mod media;
pub mod models;
pub mod profiles;
pub mod subtitle_encoding;

use engine::AppState;
use tauri::{Manager, RunEvent};

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::check_tools,
            commands::check_persian_capabilities,
            commands::discover_fonts,
            commands::probe_media,
            commands::inspect_external_subtitle,
            commands::estimate_output_size,
            commands::start_conversion,
            commands::cancel_conversion
        ])
        .build(tauri::generate_context!())
        .expect("error while building SubHardener");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            let state = app_handle.state::<AppState>();
            state.cleanup_on_exit();
        }
    });
}
