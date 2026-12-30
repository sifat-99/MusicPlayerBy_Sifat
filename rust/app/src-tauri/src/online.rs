//! YouTube Music, and the page that plays its songs.

use std::sync::Arc;

use tauri::State;
use zofio_core::Track;
use zofio_core::youtube::{OnlineHome, SearchKind};
use zofio_online::{OnlineError, YouTubeMusic};

pub struct Online {
    music: Arc<YouTubeMusic>,
    /// Address of the page with YouTube's player. `None` if it could not be served.
    pub player_page: Option<String>,
}

impl Online {
    pub fn start() -> Self {
        #[cfg(desktop)]
        let player_page = crate::player_page::start()
            .inspect_err(|error| eprintln!("Online songs cannot be played: {error}"))
            .ok();
        #[cfg(mobile)]
        let player_page = Some(crate::player_page::ADDRESS.to_owned());
        // For tests, which should not be heard.
        #[cfg(debug_assertions)]
        let player_page = player_page.map(|page| match std::env::var_os("ZOFIO_MUTED") {
            Some(_) => page + "?muted",
            None => page,
        });
        Self {
            music: Arc::default(),
            player_page,
        }
    }

    async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&YouTubeMusic) -> Result<T, OnlineError> + Send + 'static,
    ) -> Result<T, String> {
        let music = Arc::clone(&self.music);
        tauri::async_runtime::spawn_blocking(move || question(&music))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())
    }
}

#[tauri::command]
pub async fn online_home(online: State<'_, Online>) -> Result<OnlineHome, String> {
    online.ask(YouTubeMusic::home).await
}

#[tauri::command]
pub async fn online_search(
    online: State<'_, Online>,
    text: String,
    kind: SearchKind,
) -> Result<Vec<Track>, String> {
    online.ask(move |music| music.search(&text, kind)).await
}

#[tauri::command]
pub async fn online_playlist(online: State<'_, Online>, id: String) -> Result<Vec<Track>, String> {
    online.ask(move |music| music.playlist(&id)).await
}

/// Songs like this one.
#[tauri::command]
pub async fn online_similar(
    online: State<'_, Online>,
    video: String,
) -> Result<Vec<Track>, String> {
    online.ask(move |music| music.similar(&video)).await
}
