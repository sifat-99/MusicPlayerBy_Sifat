//! YouTube Music, and the page that plays its songs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::de::DeserializeOwned;
use tauri::{AppHandle, Manager, State};
use zofio_core::ipc::{Notice, Progress, events};
use zofio_core::radio::StationChoice;
use zofio_core::youtube::{Genre, OnlineHome, SearchKind, Shelf, playlist_id};
use zofio_core::{Playlist, Track, taste};
use zofio_online::radio::Radio;
use zofio_online::{Entry, Found, OnlineError, Versions, YouTubeMusic};

use crate::library::Library;
use crate::playback;

/// Home stays the same for this long, unless the user wants something else.
const FRESH_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// So do the songs chosen for the user.
const CHOSEN_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// How many songs "For you" has, and how many known ones it starts from.
const FOR_YOU: usize = 40;
const STARTS: usize = 6;

pub struct Online {
    music: Arc<YouTubeMusic>,
    radio: Arc<Radio>,
    /// What Home showed last.
    home_file: PathBuf,
    for_you_file: PathBuf,
    /// Address of the page with YouTube's player. `None` if it could not be served.
    pub player_page: Option<String>,
}

impl Online {
    pub fn start(data_folder: &Path) -> Self {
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
            radio: Arc::default(),
            home_file: data_folder.join("home.json"),
            for_you_file: data_folder.join("for-you.json"),
            player_page,
        }
    }

    pub fn radio(&self) -> Arc<Radio> {
        Arc::clone(&self.radio)
    }

    pub async fn ask<T: Send + 'static>(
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

/// What is in a file, and whether it is younger than this.
fn saved<T: DeserializeOwned>(file: &Path, fresh_for: Duration) -> (Option<T>, bool) {
    let content = std::fs::read(file)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok());
    let age = std::fs::metadata(file)
        .and_then(|file| file.modified())
        .ok()
        .and_then(|time| time.elapsed().ok());
    (content, age.is_some_and(|age| age < fresh_for))
}

/// What Home showed last, and whether that is still good enough.
pub fn saved_home(online: &Online) -> (Option<OnlineHome>, bool) {
    saved(&online.home_file, FRESH_FOR)
}

/// Different every time.
fn seed() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(1, |time| time.as_nanos() as u64)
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

/// Songs that the user may like, by what they play and their favorites. They stay for a day,
/// unless other ones are wanted. Empty until they have played or liked something online.
#[tauri::command]
pub async fn for_you(
    online: State<'_, Online>,
    library: State<'_, Library>,
    other: bool,
) -> Result<Vec<Track>, String> {
    let (before, is_fresh) = saved::<Vec<Track>>(&online.for_you_file, CHOSEN_FOR);
    let before = before.unwrap_or_default();
    if is_fresh && !other && !before.is_empty() {
        return Ok(before);
    }
    let (starts, mut known) = library.taste(STARTS, seed());
    if starts.is_empty() {
        return Ok(Vec::new());
    }
    let lists = match online
        .ask(move |music| music.similar_to_each(&starts))
        .await
    {
        // Older ones are better than none.
        Err(_) if !other && !before.is_empty() => return Ok(before),
        lists => lists?,
    };
    if other {
        known.extend(before);
    }
    let songs = taste::choose(&lists, &known, FOR_YOU);
    if let Ok(text) = serde_json::to_vec(&songs) {
        let _ = std::fs::write(&online.for_you_file, text);
    }
    Ok(songs)
}

/// The songs for what is in a playlist. Tells the window how far it is.
pub async fn find_songs(app: &AppHandle, entries: Vec<Entry>, known: Versions) -> Found {
    let wants_videos = app.state::<Library>().wants_videos();
    let handle = app.clone();
    let online = app.state::<Online>();
    let found = online.ask(move |music| {
        let tell = |progress: Progress| playback::send(&handle, events::PROGRESS, progress);
        Ok(music.songs(entries, wants_videos, &known, &tell))
    });
    found.await.unwrap_or(Found {
        is_unfinished: true,
        problem: Some(OnlineError::Unreadable),
        ..Found::default()
    })
}

/// Saves a public or unlisted playlist, or brings it up to date if it was saved before.
/// Returns all playlists afterwards.
#[tauri::command]
pub async fn save_online_playlist(app: AppHandle, link: String) -> Result<Vec<Playlist>, String> {
    let id = playlist_id(&link).ok_or(
        "This is not a link to a playlist that others can open. In YouTube Music, open the \
         playlist, press Share and copy the link.",
    )?;
    let (online, library) = (app.state::<Online>(), app.state::<Library>());
    let wanted = id.clone();
    let (title, entries) = online.ask(move |music| music.playlist(&wanted)).await?;
    let found = find_songs(&app, entries, library.song_versions()).await;
    if found.songs.is_empty() {
        return Err(match found.problem {
            Some(problem) => problem.to_string(),
            None => format!("There are no songs in {title}"),
        });
    }
    if let Some(text) = describe(&found) {
        let is_error = false;
        playback::send(&app, events::NOTICE, Notice { text, is_error });
    }
    library
        .save_online_playlist(&id, &title, found.songs, &found.versions)
        .map_err(|error| error.to_string())
}

/// What the user should know about songs that are missing.
fn describe(found: &Found) -> Option<String> {
    if found.is_unfinished {
        return Some("Some songs are still missing. Update the playlist later.".to_owned());
    }
    match found.left_out {
        0 => None,
        1 => Some("1 video has no song on YouTube Music, so it was left out.".to_owned()),
        count => Some(format!(
            "{count} videos have no song on YouTube Music, so they were left out."
        )),
    }
}

/// Radio stations, those with the most listeners first.
#[tauri::command]
pub async fn radio_stations(
    online: State<'_, Online>,
    choice: StationChoice,
) -> Result<Vec<Track>, String> {
    let radio = online.radio();
    tauri::async_runtime::spawn_blocking(move || radio.stations(&choice))
        .await
        .map_err(|error| error.to_string())?
}
