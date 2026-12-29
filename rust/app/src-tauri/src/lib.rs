//! ZOFIO's app. The window ([`zofio-ui`]) draws; everything else happens here.

mod artwork;
mod commands;
mod library;
#[cfg(desktop)]
mod media_keys;
mod playback;

use std::error::Error;

use tauri::{App, Manager};
use zofio_audio::Player;

use crate::library::Library;

/// Starts the app and returns when it closes.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Must come first: a second copy of the app only brings the first one forward.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init());
    let result = builder
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("artwork", artwork::respond)
        .invoke_handler(tauri::generate_handler![
            commands::start,
            commands::play,
            commands::queue,
            commands::control,
            commands::toggle_favorite,
            commands::save_settings,
            commands::rescan,
            commands::pick_folder,
            commands::open_project_page,
        ])
        .setup(setup)
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("ZOFIO could not start: {error}");
        std::process::exit(1);
    }
}

fn setup(app: &mut App) -> Result<(), Box<dyn Error>> {
    let paths = app.path();
    let library = Library::open(&paths.app_data_dir()?, paths.audio_dir().ok())?;
    let (player, events) = Player::new();
    app.manage(library);
    app.manage(player);
    #[cfg(desktop)]
    media_keys::connect(app.handle());
    playback::report(app.handle().clone(), events);
    library::rescan(app.handle());
    Ok(())
}
