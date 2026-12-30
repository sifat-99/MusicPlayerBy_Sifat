//! What the window can ask for.

use std::time::Duration;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use zofio_audio::Player;
use zofio_core::ipc::{PlayerCommand, QueueEntry, StartState};
use zofio_core::{Settings, TrackKey};

use crate::library::{self, Library};
use crate::playback;

const PROJECT_PAGE: &str = "https://github.com/sifat-99/MusicPlayerBy_Sifat";

type Answer<T> = Result<T, String>;

#[tauri::command]
pub fn start(library: State<Library>, player: State<Player>) -> StartState {
    StartState {
        player: playback::state(&player),
        ..library.start_state()
    }
}

/// Plays the tracks with these keys, beginning with `keys[start]`.
#[tauri::command]
pub fn play(
    library: State<Library>,
    player: State<Player>,
    keys: Vec<TrackKey>,
    start: usize,
) -> Answer<()> {
    let (tracks, start) = library
        .select(&keys, start)
        .ok_or("This song is no longer in the library")?;
    player.play(tracks, start);
    Ok(())
}

#[tauri::command]
pub fn queue(player: State<Player>) -> Vec<QueueEntry> {
    player.queue()
}

#[tauri::command]
pub fn control(player: State<Player>, command: PlayerCommand) {
    match command {
        PlayerCommand::Pause => player.pause(),
        PlayerCommand::Resume => player.resume(),
        PlayerCommand::Next => player.next(),
        PlayerCommand::Previous => player.previous(),
        PlayerCommand::Stop => player.stop(),
        PlayerCommand::JumpTo(index) => player.jump_to(index),
        PlayerCommand::Seek(millis) => player.seek(Duration::from_millis(millis)),
        PlayerCommand::Shuffle(shuffle) => player.set_shuffle(shuffle),
        PlayerCommand::Speed(speed) => player.set_speed(speed),
        PlayerCommand::Pitch(pitch) => player.set_pitch(pitch),
    }
}

/// Returns all favorites afterwards.
#[tauri::command]
pub fn toggle_favorite(library: State<Library>, key: TrackKey) -> Answer<Vec<TrackKey>> {
    library.toggle_favorite(&key).map_err(|e| e.to_string())
}

/// Returns the settings as they were saved.
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    library: State<Library>,
    settings: Settings,
) -> Answer<Settings> {
    let (settings, new_folders) = library.save_settings(settings).map_err(|e| e.to_string())?;
    if new_folders {
        library::rescan(&app);
    }
    Ok(settings)
}

#[tauri::command]
pub fn rescan(app: AppHandle) {
    library::rescan(&app);
}

/// Lets the user choose a folder. Returns `None` if they cancel.
#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Answer<Option<String>> {
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::DialogExt;
        let folder = tauri::async_runtime::spawn_blocking(move || {
            app.dialog().file().blocking_pick_folder()
        })
        .await
        .map_err(|e| e.to_string())?;
        Ok(folder.map(|folder| folder.to_string()))
    }
    #[cfg(mobile)]
    {
        let _ = app;
        Err("Choosing folders is not available on phones".to_owned())
    }
}

/// Asks for permission to see the phone's songs, then looks for them.
#[tauri::command]
pub async fn ask_for_songs(app: AppHandle) -> Answer<()> {
    #[cfg(target_os = "android")]
    crate::android::ask_for_songs(&app)
        .await
        .map_err(|e| e.to_string())?;
    library::rescan(&app);
    Ok(())
}

/// Leaves the app, as the phone's Back button does on the first page. Music plays on.
#[tauri::command]
pub async fn leave(app: AppHandle) -> Answer<()> {
    #[cfg(target_os = "android")]
    crate::android::leave(&app).map_err(|e| e.to_string())?;
    let _ = app;
    Ok(())
}

#[tauri::command]
pub fn open_project_page(app: AppHandle) -> Answer<()> {
    app.opener()
        .open_url(PROJECT_PAGE, None::<&str>)
        .map_err(|e| e.to_string())
}
