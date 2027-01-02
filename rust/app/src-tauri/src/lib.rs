//! ZOFIO's app. The window ([`zofio-ui`]) draws; everything else happens here.

mod account;
#[cfg(target_os = "android")]
mod android;
mod artwork;
mod commands;
mod keeper;
mod library;
#[cfg(desktop)]
mod media_keys;
mod online;
mod playback;
mod player_page;

use std::error::Error;
use std::sync::Arc;

use tauri::{App, Manager, RunEvent};
use zofio_audio::{Broadcast, Player};

use crate::account::GoogleAccount;
use crate::keeper::{Keeper, SleepTimer};
use crate::library::Library;
use crate::online::Online;

/// Starts the app and returns when it closes.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[cfg_attr(mobile, allow(unsafe_code))]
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
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_zofio_mobile::init());
    #[cfg(mobile)]
    let builder = builder.register_uri_scheme_protocol("player", player_page::respond);
    let result = builder
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("artwork", artwork::respond)
        .invoke_handler(tauri::generate_handler![
            commands::start,
            commands::play,
            commands::play_stations,
            commands::enqueue,
            commands::queue,
            commands::control,
            commands::toggle_favorite,
            commands::add_playlist,
            commands::save_playlist,
            commands::delete_playlist,
            commands::save_settings,
            commands::rescan,
            commands::pick_folder,
            commands::ask_for_songs,
            commands::leave,
            commands::open_outside,
            online::online_home,
            online::online_search,
            online::online_mix,
            online::online_genre,
            online::online_similar,
            online::for_you,
            online::save_online_playlist,
            online::radio_stations,
            account::log_in,
            account::stop_login,
            account::log_out,
            account::refresh_account,
            account::account_playlist,
            keeper::save_online_session,
            keeper::save_online_progress,
            keeper::played_online,
            keeper::sleep_after,
        ])
        .setup(setup)
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::Exit = event {
                keeper::save_now(app);
            }
        }),
        Err(error) => {
            eprintln!("ZOFIO could not start: {error}");
            std::process::exit(1);
        }
    }
}

fn setup(app: &mut App) -> Result<(), Box<dyn Error>> {
    let paths = app.path();
    // Phones list the songs in all of their folders themselves.
    let main_folder = paths.audio_dir().ok().filter(|_| cfg!(desktop));
    let data_folder = paths.app_data_dir()?;
    let library = Library::open(&data_folder, main_folder)?;
    let online = Online::start(&data_folder);
    let radio = online.radio();
    let (player, events) = Player::with_stations(Arc::new(move |url| {
        let station = radio.connect(url)?;
        Ok(Broadcast {
            sound: station.sound,
            mime: station.mime,
            title: station.title,
        })
    }));
    app.manage(library);
    app.manage(player);
    app.manage(Keeper::default());
    app.manage(SleepTimer::default());
    keeper::restore(app.handle());
    app.manage(online);
    app.manage(GoogleAccount::open(&data_folder));
    #[cfg(desktop)]
    media_keys::connect(app.handle());
    #[cfg(target_os = "android")]
    android::connect(app.handle())?;
    playback::report(app.handle().clone(), events);
    library::rescan(app.handle());
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Android only knows the version in Tauri's settings, everything else the crate's.
    #[test]
    fn both_places_name_the_same_version() {
        let settings = include_str!("../tauri.conf.json");
        let version = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(settings.contains(&version));
    }
}
