//! The songs, settings and favorites, and scanning for new songs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Manager};
use zofio_core::ipc::{LibraryState, Notice, StartState, events};
use zofio_core::taste;
use zofio_core::{Favorites, Playlist, Session, Settings, Track, TrackKey};
use zofio_library::{Problem, Scan, Store, StoreError};

use crate::{keeper, playback};

/// How many of the songs played most count as known.
const KNOWN: usize = 500;

pub struct Library {
    artwork_folder: PathBuf,
    /// Scanned along with the folders the user has added.
    main_folder: Option<PathBuf>,
    inner: Mutex<Inner>,
}

struct Inner {
    store: Store,
    tracks: Vec<Track>,
    settings: Settings,
    favorites: Favorites,
    playlists: Vec<Playlist>,
    scan: ScanStatus,
    needs_permission: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum ScanStatus {
    Idle,
    Running,
    /// Something changed during a scan, so another must follow.
    RunAgain,
}

impl Library {
    pub fn open(
        data_folder: &Path,
        main_folder: Option<PathBuf>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        std::fs::create_dir_all(data_folder)?;
        let store = Store::open(&data_folder.join("zofio.db"))?;
        Ok(Self {
            artwork_folder: data_folder.join("artwork"),
            main_folder,
            inner: Mutex::new(Inner {
                tracks: store.tracks()?,
                settings: store.settings()?,
                favorites: store.favorites()?,
                playlists: store.playlists()?,
                scan: ScanStatus::Idle,
                needs_permission: false,
                store,
            }),
        })
    }

    pub fn artwork_folder(&self) -> &Path {
        &self.artwork_folder
    }

    pub fn start_state(&self) -> StartState {
        let inner = self.lock();
        StartState {
            library: self.state(&inner),
            favorites: inner.favorites.tracks().to_vec(),
            playlists: inner.playlists.clone(),
            // Without them the app is still useful.
            recent: inner.store.recent(keeper::RECENT).unwrap_or_default(),
            settings: inner.settings.clone(),
            player: Default::default(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            is_phone: cfg!(mobile),
            player_page: None,
            online_session: None,
            home: None,
            is_home_fresh: false,
            login: Default::default(),
        }
    }

    /// The songs with these keys. Those that have disappeared are left out.
    pub fn find(&self, keys: &[TrackKey]) -> Vec<Track> {
        let inner = self.lock();
        let by_key: HashMap<TrackKey, &Track> = inner
            .tracks
            .iter()
            .map(|track| (track.key(), track))
            .collect();
        keys.iter()
            .filter_map(|key| by_key.get(key).copied().cloned())
            .collect()
    }

    /// What was playing when the app was closed. Without it the app just starts empty.
    pub fn session(&self) -> Option<Session> {
        self.lock().store.session().ok().flatten()
    }

    pub fn save_session(&self, session: Option<&Session>) -> Result<(), StoreError> {
        self.lock().store.save_session(session)
    }

    pub fn save_progress(&self, place: usize, position_ms: u64) -> Result<(), StoreError> {
        self.lock().store.save_progress(place, position_ms)
    }

    /// Returns the songs played last, newest first.
    pub fn add_to_history(&self, track: &Track) -> Result<Vec<Track>, StoreError> {
        let mut inner = self.lock();
        inner.store.add_to_history(track)?;
        inner.store.recent(keeper::RECENT)
    }

    /// Online songs to find similar ones of, and all songs that the user knows already.
    pub fn taste(&self, count: usize, seed: u64) -> (Vec<Track>, Vec<Track>) {
        let inner = self.lock();
        // Without them there is only less to go by.
        let most_played = inner.store.most_played(KNOWN).unwrap_or_default();
        let recent = inner.store.recent(keeper::RECENT).unwrap_or_default();
        let mut favorites = inner.favorites.tracks().to_vec();
        favorites.reverse();
        let starts = taste::starting_points(&[&most_played, &favorites, &recent], count, seed);
        (starts, [most_played, recent, favorites].concat())
    }

    /// The songs of videos that were looked for before.
    pub fn song_versions(&self) -> HashMap<String, Option<Track>> {
        self.lock().store.song_versions().unwrap_or_default()
    }

    /// Saves the songs of a playlist on YouTube, as a new playlist or in the one that follows it.
    /// An existing one keeps its name, which the user may have changed.
    pub fn save_online_playlist(
        &self,
        online_id: &str,
        title: &str,
        songs: Vec<Track>,
        versions: &HashMap<String, Option<Track>>,
    ) -> Result<Vec<Playlist>, StoreError> {
        let known = self
            .lock()
            .playlists
            .iter()
            .find(|list| list.online_id.as_deref() == Some(online_id))
            .cloned();
        self.change_playlists(|store| {
            store.add_song_versions(versions)?;
            match known {
                Some(mut playlist) => {
                    playlist.tracks = songs;
                    store.save_playlist(&playlist)
                }
                None => store.add_playlist(title, &songs, Some(online_id)),
            }
        })
    }

    pub fn wants_videos(&self) -> bool {
        self.lock().settings.music_videos
    }

    /// Makes a change to the playlists and returns all of them afterwards.
    pub fn change_playlists(
        &self,
        change: impl FnOnce(&mut Store) -> Result<(), StoreError>,
    ) -> Result<Vec<Playlist>, StoreError> {
        let mut inner = self.lock();
        change(&mut inner.store)?;
        inner.playlists = inner.store.playlists()?;
        Ok(inner.playlists.clone())
    }

    /// The tracks for `keys` and the place of `keys[start]` among them. Tracks that have
    /// disappeared are left out.
    pub fn select(&self, keys: &[TrackKey], start: usize) -> Option<(Vec<Track>, usize)> {
        let inner = self.lock();
        let by_key: HashMap<TrackKey, &Track> = inner
            .tracks
            .iter()
            .map(|track| (track.key(), track))
            .collect();
        let wanted = by_key.get(keys.get(start)?)?.key();
        let tracks: Vec<Track> = keys
            .iter()
            .filter_map(|key| by_key.get(key).copied().cloned())
            .collect();
        let start = tracks.iter().position(|track| track.key() == wanted)?;
        Some((tracks, start))
    }

    /// Returns all favorites afterwards.
    pub fn toggle_favorite(&self, track: &Track) -> Result<Vec<Track>, StoreError> {
        let mut inner = self.lock();
        let mut favorites = inner.favorites.clone();
        favorites.toggle(track);
        inner.store.save_favorites(&favorites)?;
        inner.favorites = favorites;
        Ok(inner.favorites.tracks().to_vec())
    }

    /// Returns the settings as saved, and whether different folders must be scanned.
    pub fn save_settings(&self, settings: Settings) -> Result<(Settings, bool), StoreError> {
        let settings = settings.normalized();
        let mut inner = self.lock();
        inner.store.save_settings(&settings)?;
        let new_folders = settings.music_paths != inner.settings.music_paths;
        inner.settings = settings.clone();
        Ok((settings, new_folders))
    }

    fn state(&self, inner: &Inner) -> LibraryState {
        LibraryState {
            tracks: inner.tracks.clone(),
            main_folder: self
                .main_folder
                .as_ref()
                .map(|folder| folder.to_string_lossy().into_owned()),
            scanning: inner.scan != ScanStatus::Idle,
            needs_permission: inner.needs_permission,
        }
    }

    /// Looks through the folders once. Returns what the user should know about.
    #[cfg(not(target_os = "android"))]
    fn scan_once(&self) -> Result<Vec<Problem>, StoreError> {
        let (known, folders) = {
            let inner = self.lock();
            let added = inner.settings.music_paths.iter().map(PathBuf::from);
            let folders: Vec<PathBuf> = self.main_folder.clone().into_iter().chain(added).collect();
            (inner.store.file_stamps()?, folders)
        };
        // Not locked here, so that the app can be used during a long scan.
        self.save(zofio_library::scan(
            &folders,
            &known,
            &self.artwork_folder,
            |_| {},
        ))
    }

    /// Looks through the phone's songs once. `None` means that they cannot be seen, and
    /// changes nothing.
    #[cfg(target_os = "android")]
    fn scan_phone(&self, songs: Option<Vec<PathBuf>>) -> Result<Vec<Problem>, StoreError> {
        let known = {
            let mut inner = self.lock();
            inner.needs_permission = songs.is_none();
            inner.store.file_stamps()?
        };
        let Some(songs) = songs else {
            return Ok(Vec::new());
        };
        self.save(zofio_library::scan_files(
            &songs,
            &known,
            &self.artwork_folder,
            |_| {},
        ))
    }

    #[cfg(target_os = "android")]
    pub fn needs_permission(&self) -> bool {
        self.lock().needs_permission
    }

    fn save(&self, result: Scan) -> Result<Vec<Problem>, StoreError> {
        let mut inner = self.lock();
        inner
            .store
            .update_tracks(&result.changed, &result.removed)?;
        inner.tracks = inner.store.tracks()?;
        // The user did not choose the main folder, so it may well not exist.
        let is_expected = |problem: &Problem| Some(&problem.path) == self.main_folder.as_ref();
        Ok(result
            .problems
            .into_iter()
            .filter(|p| !is_expected(p))
            .collect())
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Every change is saved first and then made in one step, so this stays usable.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Looks for new, changed and deleted songs in the background, then tells the window.
pub fn rescan(app: &AppHandle) {
    {
        let library = app.state::<Library>();
        let mut inner = library.lock();
        if inner.scan != ScanStatus::Idle {
            inner.scan = ScanStatus::RunAgain;
            return;
        }
        inner.scan = ScanStatus::Running;
        playback::send(app, events::LIBRARY, library.state(&inner));
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let library = app.state::<Library>();
        loop {
            let notice = match scan(&app, &library) {
                Ok(problems) => describe(&problems),
                Err(error) => Some(format!("The library could not be updated: {error}")),
            };
            if let Some(text) = notice {
                let is_error = true;
                playback::send(&app, events::NOTICE, Notice { text, is_error });
            }
            let mut inner = library.lock();
            let again = inner.scan == ScanStatus::RunAgain;
            inner.scan = if again {
                ScanStatus::Running
            } else {
                ScanStatus::Idle
            };
            playback::send(&app, events::LIBRARY, library.state(&inner));
            if !again {
                return;
            }
        }
    });
}

type ScanResult = Result<Vec<Problem>, Box<dyn std::error::Error>>;

#[cfg(not(target_os = "android"))]
fn scan(_: &AppHandle, library: &Library) -> ScanResult {
    Ok(library.scan_once()?)
}

#[cfg(target_os = "android")]
fn scan(app: &AppHandle, library: &Library) -> ScanResult {
    let songs = app.state::<tauri_plugin_zofio_mobile::Mobile>().songs()?;
    Ok(library.scan_phone(songs)?)
}

fn describe(problems: &[Problem]) -> Option<String> {
    let first = problems.first()?.path.display();
    Some(match problems.len() {
        1 => format!("Could not read {first}"),
        count => format!("Could not read {first} and {} more", count - 1),
    })
}

#[cfg(test)]
mod tests {
    use zofio_core::Source;

    use super::*;

    struct Rig {
        folder: tempfile::TempDir,
        library: Library,
    }

    /// A library that has scanned a folder with songs of these names.
    fn rig(songs: &[&str]) -> Rig {
        let folder = tempfile::tempdir().expect("a folder");
        let music = folder.path().join("Music");
        std::fs::create_dir(&music).expect("created");
        for song in songs {
            std::fs::write(music.join(song), "not really music").expect("saved");
        }
        let library = Library::open(&folder.path().join("data"), Some(music)).expect("opened");
        assert_eq!(library.scan_once().expect("scanned"), []);
        Rig { folder, library }
    }

    fn keys(library: &Library) -> Vec<TrackKey> {
        library.lock().tracks.iter().map(Track::key).collect()
    }

    #[test]
    fn playing_skips_songs_that_have_disappeared() {
        let Rig { library, .. } = rig(&["a.mp3", "b.mp3"]);
        let [a, b] = [0, 1].map(|index| keys(&library)[index].clone());
        let gone = TrackKey::from("file:/gone.mp3".to_owned());
        let list = [gone, a, b.clone()];
        let (tracks, start) = library.select(&list, 2).expect("found");
        assert_eq!((tracks.len(), start), (2, 1));
        assert_eq!(tracks[start].key(), b);
        assert!(library.select(&list, 0).is_none());
        assert!(library.select(&list, 9).is_none());
        assert!(library.select(&[], 0).is_none());
    }

    #[test]
    fn choices_and_songs_survive_a_restart() {
        let Rig { folder, library } = rig(&["a.mp3"]);
        let song = library.lock().tracks[0].clone();
        let video_id = "online".to_owned();
        let online = Track::new(Source::Online { video_id }, "Online");
        library.toggle_favorite(&song).expect("saved");
        let favorites = library.toggle_favorite(&online).expect("saved");
        assert_eq!(favorites, [song.clone(), online.clone()]);
        let extra = folder.path().join("More");
        std::fs::create_dir(&extra).expect("created");
        std::fs::write(extra.join("c.mp3"), "x").expect("saved");
        let settings = Settings {
            accent_color: 0x12_34_56,
            music_paths: vec![extra.to_string_lossy().into_owned()],
            ..Settings::default()
        };
        let (_, new_folders) = library.save_settings(settings.clone()).expect("saved");
        assert!(new_folders);
        assert!(!library.save_settings(settings.clone()).expect("saved").1);
        library.scan_once().expect("scanned");
        drop(library);

        let again = Library::open(&folder.path().join("data"), None).expect("opened");
        let state = again.start_state();
        assert_eq!(state.settings, settings);
        assert_eq!(state.favorites, [song, online]);
        assert_eq!(state.library.tracks.len(), 2);
    }

    #[test]
    fn a_followed_playlist_is_saved_once_and_keeps_its_name() {
        let Rig { library, .. } = rig(&[]);
        let song = |id: &str| {
            let video_id = id.to_owned();
            Track::new(Source::Online { video_id }, id)
        };
        let versions = HashMap::from([("video".to_owned(), Some(song("a")))]);
        let save = |songs| library.save_online_playlist("PLrain", "Rain", songs, &versions);
        let mut list = save(vec![song("a")]).expect("saved").remove(0);
        assert_eq!((list.name.as_str(), list.tracks.len()), ("Rain", 1));
        list.name = "My rain".to_owned();
        library
            .change_playlists(|store| store.save_playlist(&list))
            .expect("renamed");
        let lists = save(vec![song("a"), song("b")]).expect("saved");
        assert_eq!(lists.len(), 1);
        assert_eq!(
            (lists[0].name.as_str(), lists[0].tracks.len()),
            ("My rain", 2)
        );
        assert_eq!(library.song_versions(), versions);
    }

    #[test]
    fn what_was_played_and_liked_shows_the_taste() {
        let Rig { library, .. } = rig(&[]);
        let song = |id: &str| {
            let video_id = id.to_owned();
            Track::new(Source::Online { video_id }, id)
        };
        assert_eq!(library.taste(5, 1), (Vec::new(), Vec::new()));
        library.add_to_history(&song("played")).expect("saved");
        library.toggle_favorite(&song("liked")).expect("saved");
        let (mut starts, known) = library.taste(5, 1);
        starts.sort_by_key(Track::key);
        assert_eq!(starts, [song("liked"), song("played")]);
        assert!(known.contains(&song("liked")) && known.contains(&song("played")));
    }

    #[test]
    fn only_chosen_folders_are_reported_as_missing() {
        let Rig { folder, library } = rig(&[]);
        std::fs::remove_dir(folder.path().join("Music")).expect("removed");
        assert_eq!(library.scan_once().expect("scanned"), []);
        let missing = folder.path().join("USB").to_string_lossy().into_owned();
        let settings = Settings {
            music_paths: vec![missing.clone()],
            ..Settings::default()
        };
        library.save_settings(settings).expect("saved");
        let problems = library.scan_once().expect("scanned");
        assert_eq!(
            describe(&problems),
            Some(format!("Could not read {missing}"))
        );
    }
}
