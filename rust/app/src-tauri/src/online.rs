//! YouTube Music, and the page that plays its songs.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::State;
use zofio_core::Track;
use zofio_core::youtube::{Genre, OnlineHome, SearchKind, Shelf};
use zofio_online::{OnlineError, YouTubeMusic};

/// Home stays the same for this long, unless the user wants something else.
const FRESH_FOR: Duration = Duration::from_secs(6 * 60 * 60);

pub struct Online {
    music: Arc<YouTubeMusic>,
    /// What Home showed last.
    home_file: PathBuf,
    /// Address of the page with YouTube's player. `None` if it could not be served.
    pub player_page: Option<String>,
}

impl Online {
    pub fn start(home_file: PathBuf) -> Self {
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
            home_file,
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

/// What Home showed last, and whether that is still good enough.
pub fn saved_home(online: &Online) -> (Option<OnlineHome>, bool) {
    let home = std::fs::read(&online.home_file)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok());
    let age = std::fs::metadata(&online.home_file)
        .and_then(|file| file.modified())
        .ok()
        .and_then(|time| time.elapsed().ok());
    (home, age.is_some_and(|age| age < FRESH_FOR))
}

#[tauri::command]
pub async fn online_home(online: State<'_, Online>) -> Result<OnlineHome, String> {
    let home = online.ask(YouTubeMusic::home).await?;
    // Without it the next start only takes a little longer.
    if let Ok(text) = serde_json::to_vec(&home) {
        let _ = std::fs::write(&online.home_file, text);
    }
    Ok(home)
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
pub async fn online_mix(online: State<'_, Online>, id: String) -> Result<Vec<Track>, String> {
    online.ask(move |music| music.mix(&id)).await
}

#[tauri::command]
pub async fn online_genre(online: State<'_, Online>, genre: Genre) -> Result<Vec<Shelf>, String> {
    online.ask(move |music| music.genre(&genre)).await
}

/// Songs like this one.
#[tauri::command]
pub async fn online_similar(online: State<'_, Online>, track: Track) -> Result<Vec<Track>, String> {
    online.ask(move |music| music.similar(&track)).await
}
