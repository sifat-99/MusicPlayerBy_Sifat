//! What the window can ask for.

use std::time::Duration;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use zofio_audio::Player;
use zofio_core::ipc::{OutsidePage, PlayerCommand, QueueEntry, StartState};
use zofio_core::{Playlist, Settings, Track, TrackKey};

use crate::account::GoogleAccount;
use crate::keeper::{self, Keeper};
use crate::library::{self, Library};
use crate::online::{self, Online};
use crate::playback;

type Answer<T> = Result<T, String>;

#[tauri::command]
pub fn start(
    library: State<Library>,
    player: State<Player>,
    online: State<Online>,
    keeper: State<Keeper>,
    account: State<GoogleAccount>,
) -> StartState {
    let (home, is_home_fresh) = online::saved_home(&online);
    StartState {
        player: playback::state(&player),
        player_page: online.player_page.clone(),
        online_session: keeper::online_session(&keeper, &library),
        home,
        is_home_fresh,
        login: account.login(),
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

/// Plays a radio station. The others are for the buttons "Next" and "Previous".
#[tauri::command]
pub fn play_stations(player: State<Player>, stations: Vec<Track>, start: usize) -> Answer<()> {
    if start >= stations.len() || !stations.iter().all(Track::is_station) {
        return Err("This is not a radio station".to_owned());
    }
    player.play(stations, start);
    Ok(())
}

/// Adds songs after the current one, or at the end of the queue.
#[tauri::command]
pub fn enqueue(library: State<Library>, player: State<Player>, keys: Vec<TrackKey>, is_next: bool) {
    player.enqueue(library.find(&keys), is_next);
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
        PlayerCommand::Repeat(repeat) => player.set_repeat(repeat),
        PlayerCommand::Remove(index) => player.remove(index),
        PlayerCommand::Speed(speed) => player.set_speed(speed),
        PlayerCommand::Pitch(pitch) => player.set_pitch(pitch),
    }
}

/// Returns all favorites afterwards.
#[tauri::command]
pub fn toggle_favorite(library: State<Library>, track: Track) -> Answer<Vec<Track>> {
    library.toggle_favorite(&track).map_err(|e| e.to_string())
}

/// Returns all playlists afterwards, like the other playlist commands.
#[tauri::command]
pub fn add_playlist(
    library: State<Library>,
    name: String,
    tracks: Vec<Track>,
) -> Answer<Vec<Playlist>> {
    library
        .change_playlists(|store| store.add_playlist(&name, &tracks, None))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_playlist(library: State<Library>, playlist: Playlist) -> Answer<Vec<Playlist>> {
    library
        .change_playlists(|store| store.save_playlist(&playlist))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_playlist(library: State<Library>, id: i64) -> Answer<Vec<Playlist>> {
    library
        .change_playlists(|store| store.delete_playlist(id))
        .map_err(|e| e.to_string())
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

/// Opens a page in the browser.
#[tauri::command]
pub fn open_outside(app: AppHandle, page: OutsidePage) -> Answer<()> {
    let address = match page {
        OutsidePage::Project => "https://github.com/sifat-99/MusicPlayerBy_Sifat",
        OutsidePage::GoogleProject => "https://console.cloud.google.com/auth/overview/personal",
        OutsidePage::GooglePermissions => "https://myaccount.google.com/connections",
        OutsidePage::YoutubeTerms => "https://www.youtube.com/t/terms",
        OutsidePage::GooglePrivacy => "https://policies.google.com/privacy",
    };
    app.opener()
        .open_url(address, None::<&str>)
        .map_err(|e| e.to_string())
}
