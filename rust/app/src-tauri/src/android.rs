//! The phone's notification, lock screen and headphones, and its permissions.

use tauri::plugin::mobile::PluginInvokeError;
use tauri::{AppHandle, Manager};
use tauri_plugin_zofio_mobile::{Event, Mobile, NowPlaying};
use zofio_audio::Player;
use zofio_core::Artwork;
use zofio_core::ipc::{PlayerState, events};
use zofio_online::google::PERMISSION;

use crate::library::{self, Library};
use crate::{keeper, playback};

pub fn connect(app: &AppHandle) -> Result<(), PluginInvokeError> {
    app.state::<Mobile>().listen(app, obey)
}

/// Runs on Android's main thread, so nothing here may wait for [`Mobile`].
fn obey(app: &AppHandle, event: Event) {
    let player = app.state::<Player>();
    match event {
        Event::Play => player.resume(),
        Event::Pause => player.pause(),
        Event::Next => player.next(),
        Event::Previous => player.previous(),
        // Nothing is lost when a car, a watch or a headset stops the music.
        Event::Stop => player.pause(),
        Event::Close => {
            player.pause();
            keeper::save_now(app);
        }
        Event::Seek { position_ms } => player.seek(std::time::Duration::from_millis(position_ms)),
        Event::Shown => {
            playback::set_window_hidden(false);
            playback::send(app, events::PLAYER, playback::state(&player));
            // The user may be back from allowing it in the system's settings.
            if app.state::<Library>().needs_permission() {
                library::rescan(app);
            }
        }
        Event::Hidden => {
            playback::set_window_hidden(true);
            keeper::save_now(app);
        }
        Event::SongsChanged => library::rescan(app),
    }
}

/// Can be called on any thread except Android's main thread.
pub fn update(app: &AppHandle, now: &PlayerState) {
    let track = now.track.as_ref();
    let artwork = track.and_then(|track| match track.artwork.as_ref()? {
        Artwork::Cached { file } => Some(app.state::<Library>().artwork_folder().join(file)),
        Artwork::Url { .. } => None,
    });
    let (title, artist) = now.names().unwrap_or_default();
    let shown = NowPlaying {
        status: now.status,
        title: title.to_owned(),
        artist: artist.map(str::to_owned),
        album: track.and_then(|track| track.album.clone()),
        artwork,
        position_ms: now.position_ms,
        duration_ms: now.duration_ms,
        speed: now.speed,
        live: now.on_air.is_some(),
    };
    if let Err(error) = app.state::<Mobile>().update(shown) {
        eprintln!("The notification could not be updated: {error}");
    }
}

pub async fn ask_for_songs(app: &AppHandle) -> Result<(), PluginInvokeError> {
    app.state::<Mobile>().ask_for_songs().await
}

pub fn leave(app: &AppHandle) -> Result<(), PluginInvokeError> {
    app.state::<Mobile>().leave()
}

/// Access to the user's YouTube account for an hour. `asks` lets Google ask for it. Otherwise
/// there is none if the user has not allowed it before.
pub async fn google_access(app: &AppHandle, asks: bool) -> Result<Option<String>, String> {
    app.state::<Mobile>()
        .google_access(PERMISSION, asks)
        .await
        .map_err(|error| error.to_string())
}

/// The phone keeps the access for later, until it is told not to.
pub async fn forget_google_access(app: &AppHandle, access: String) -> Result<(), String> {
    app.state::<Mobile>()
        .forget_google_access(access)
        .await
        .map_err(|error| error.to_string())
}
