//! What ZOFIO needs from phones. The other side is written in Kotlin, in `android/`.
//!
//! The sound itself is made by `zofio-audio`. This keeps it playing in the background and
//! connects it to the notification, the lock screen, headphones and phone calls.
#![cfg(target_os = "android")]

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};
use zofio_core::ipc::PlayerStatus;

/// Something that happened outside the app's window.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    Seek {
        #[serde(rename = "positionMs")]
        position_ms: u64,
    },
    /// The user swiped the app away.
    Close,
    /// The app came to the front.
    Shown,
    /// The app can no longer be seen.
    Hidden,
    /// Songs were added to the phone, changed or deleted.
    SongsChanged,
}

/// What the notification and the lock screen show.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub status: PlayerStatus,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The cover's file.
    pub artwork: Option<PathBuf>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub speed: f64,
    /// It arrives over the internet, and cannot be rewound.
    pub live: bool,
}

pub struct Mobile(PluginHandle<Wry>);

/// Adds [`Mobile`] to the app's state.
pub fn init() -> TauriPlugin<Wry> {
    Builder::new("zofio-mobile")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("com.sifat.dev.zofio.mobile", "MobilePlugin")?;
            app.manage(Mobile(handle));
            Ok(())
        })
        .build()
}

impl Mobile {
    /// Calls `handle` for every event. Call this once.
    pub fn listen(
        &self,
        app: &AppHandle,
        handle: impl Fn(&AppHandle, Event) + Send + Sync + 'static,
    ) -> Result<(), PluginInvokeError> {
        #[derive(Serialize)]
        struct Listen {
            handler: Channel,
        }
        let app = app.clone();
        let handler = Channel::new(move |body: InvokeResponseBody| {
            handle(&app, body.deserialize()?);
            Ok(())
        });
        self.0.run_mobile_plugin("listen", Listen { handler })
    }

    pub fn update(&self, now: NowPlaying) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin("update", now)
    }

    /// The files of all songs on the phone, or `None` without permission to see them.
    pub fn songs(&self) -> Result<Option<Vec<PathBuf>>, PluginInvokeError> {
        #[derive(Deserialize)]
        struct Songs {
            files: Option<Vec<PathBuf>>,
        }
        let songs: Songs = self.0.run_mobile_plugin("songs", ())?;
        Ok(songs.files)
    }

    /// Asks the user for permission to see the phone's songs, and waits for the answer.
    pub async fn ask_for_songs(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin_async("askForSongs", ()).await
    }

    /// Access to the user's Google account for an hour, as far as `permission` goes. If they
    /// have not allowed it yet, Google asks them, or there is none if it must not ask.
    pub async fn google_access(
        &self,
        permission: &'static str,
        asks: bool,
    ) -> Result<Option<String>, PluginInvokeError> {
        #[derive(Serialize)]
        struct Question {
            permission: &'static str,
            asks: bool,
        }
        #[derive(Deserialize)]
        struct Answer {
            access: Option<String>,
        }
        let question = Question { permission, asks };
        let answer: Answer = self
            .0
            .run_mobile_plugin_async("googleAccess", question)
            .await?;
        Ok(answer.access)
    }

    /// The phone keeps the access for later, until it is told not to.
    pub async fn forget_google_access(&self, access: String) -> Result<(), PluginInvokeError> {
        #[derive(Serialize)]
        struct Forget {
            access: String,
        }
        self.0
            .run_mobile_plugin_async("forgetGoogleAccess", Forget { access })
            .await
    }

    /// Goes to the home screen while the app keeps running.
    pub fn leave(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin("leave", ())
    }
}
