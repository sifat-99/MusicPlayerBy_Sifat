//! The phone's notification, lock screen and headphones, and its permissions.

use tauri::plugin::mobile::PluginInvokeError;
use tauri::{AppHandle, Manager};
use tauri_plugin_zofio_mobile::{Event, Mobile, NowPlaying};
use zofio_audio::Player;
use zofio_core::Artwork;
use zofio_core::ipc::{PlayerState, events};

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
    let shown = NowPlaying {
        status: now.status,
        title: track.map(|track| track.title.clone()).unwrap_or_default(),
        artist: track.and_then(|track| track.artist.clone()),
        album: track.and_then(|track| track.album.clone()),
        artwork,
        position_ms: now.position_ms,
        duration_ms: now.duration_ms,
        speed: now.speed,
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
