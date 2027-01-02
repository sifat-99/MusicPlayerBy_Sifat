//! The computer's media keys, and what it shows as playing now.

use std::cell::RefCell;
use std::time::Duration;

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use tauri::{AppHandle, Manager};
use zofio_audio::Player;
use zofio_core::Artwork;
use zofio_core::ipc::{PlayerState, PlayerStatus};

use crate::library::Library;

thread_local! {
    /// Only ever used on the main thread, as macOS requires.
    static CONTROLS: RefCell<Option<MediaControls>> = const { RefCell::new(None) };
}

/// Must be called on the main thread. Without media keys the app still works, so a failure
/// is only logged.
pub fn connect(app: &AppHandle) {
    #[cfg(windows)]
    let hwnd = app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map(|handle| handle.0.cast());
    #[cfg(not(windows))]
    let hwnd = None;
    let config = PlatformConfig {
        display_name: "ZOFIO",
        dbus_name: "zofio",
        hwnd,
    };
    let handle = app.clone();
    let controls = MediaControls::new(config).and_then(|mut controls| {
        controls.attach(move |event| obey(&handle.state::<Player>(), event))?;
        Ok(controls)
    });
    match controls {
        Ok(controls) => CONTROLS.set(Some(controls)),
        Err(error) => eprintln!("Media keys are not available: {error:?}"),
    }
}

fn obey(player: &Player, event: MediaControlEvent) {
    match event {
        MediaControlEvent::Play => player.resume(),
        MediaControlEvent::Pause => player.pause(),
        MediaControlEvent::Toggle if player.snapshot().status == PlayerStatus::Playing => {
            player.pause();
        }
        MediaControlEvent::Toggle => player.resume(),
        MediaControlEvent::Next => player.next(),
        MediaControlEvent::Previous => player.previous(),
        MediaControlEvent::Stop => player.pause(),
        MediaControlEvent::SetPosition(MediaPosition(position)) => player.seek(position),
        _ => {}
    }
}

/// Can be called on any thread.
pub fn update(app: &AppHandle, now: &PlayerState) {
    let now = now.clone();
    let folder = app.state::<Library>().artwork_folder().to_owned();
    // Fails only while the app is closing.
    let _ = app.run_on_main_thread(move || {
        CONTROLS.with_borrow_mut(|controls| {
            let Some(controls) = controls else { return };
            let progress = Some(MediaPosition(Duration::from_millis(now.position_ms)));
            let playback = match now.status {
                PlayerStatus::Playing => MediaPlayback::Playing { progress },
                PlayerStatus::Paused => MediaPlayback::Paused { progress },
                PlayerStatus::Stopped => MediaPlayback::Stopped,
            };
            let track = now.track.as_ref();
            let cover = track.and_then(|track| match track.artwork.as_ref()? {
                Artwork::Url { url } => Some(url.clone()),
                Artwork::Cached { file } => {
                    let url = tauri::Url::from_file_path(folder.join(file)).ok()?;
                    Some(url.to_string())
                }
            });
            let names = now.names();
            // Nothing useful can be done if the system refuses.
            let _ = controls.set_metadata(MediaMetadata {
                title: names.map(|(title, _)| title),
                artist: names.and_then(|(_, artist)| artist),
                album: track.and_then(|track| track.album.as_deref()),
                cover_url: cover.as_deref(),
                duration: now.duration_ms.map(Duration::from_millis),
            });
            let _ = controls.set_playback(playback);
        });
    });
}
