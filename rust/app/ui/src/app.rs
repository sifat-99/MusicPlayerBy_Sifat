//! Everything the screens share.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde::de::DeserializeOwned;
use zofio_core::ipc::{
    LibraryState, Notice, PlayerCommand, PlayerState, PlayerStatus, QueueEntry, StartState, events,
};
use zofio_core::{Settings, Track, TrackKey, library};

use crate::bridge;

pub type Songs = Arc<Vec<Track>>;

const NOTICE_TIME: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Home,
    Songs,
    Library,
    Folders,
    Favorites,
    Settings,
    Effects {
        from_player: bool,
    },
    Folder(String),
    Artist(Option<String>),
    /// The album that contains this track.
    Album(TrackKey),
}

#[derive(Serialize)]
struct NoArguments {}

/// The app's state. Copying it copies only handles.
#[derive(Clone, Copy)]
pub struct App {
    pub started: RwSignal<bool>,
    pub library: RwSignal<LibraryState>,
    /// Songs the settings allow, sorted by title.
    pub songs: Memo<Songs>,
    pub settings: RwSignal<Settings>,
    /// Oldest first.
    pub favorites: RwSignal<Vec<TrackKey>>,
    favorite_set: Memo<HashSet<TrackKey>>,
    pub player: RwSignal<PlayerState>,
    pub current: Memo<Option<TrackKey>>,
    pub playing: Memo<bool>,
    /// In the order it plays.
    pub queue: RwSignal<Arc<Vec<QueueEntry>>>,
    pub version: RwSignal<String>,
    pub is_phone: RwSignal<bool>,
    pub notice: RwSignal<Option<Notice>>,
    /// The open page, on top of the ones to go back to.
    pages: RwSignal<Vec<Page>>,
    pub player_open: RwSignal<bool>,
    // Pages are rebuilt when they open, so what they have to remember is kept here.
    pub library_shows_albums: RwSignal<bool>,
    pub home_search: RwSignal<String>,
    pub songs_search: RwSignal<String>,
    pub quick_picks_seed: RwSignal<u64>,
}

pub fn random_seed() -> u64 {
    js_sys::Math::random().to_bits()
}

pub fn use_app() -> App {
    expect_context()
}

impl App {
    /// Connects to the background part. Call once, at the start.
    pub fn start() -> Self {
        let library = RwSignal::new(LibraryState::default());
        let settings = RwSignal::new(Settings::default());
        let favorites = RwSignal::new(Vec::new());
        let player = RwSignal::new(PlayerState::default());
        let app = Self {
            started: RwSignal::new(false),
            songs: Memo::new(move |_| {
                library.with(|library| {
                    let mut songs = settings.with(|s| library::visible(&library.tracks, s));
                    library::sort_by_title(&mut songs);
                    Arc::new(songs.into_iter().cloned().collect())
                })
            }),
            library,
            settings,
            favorites,
            favorite_set: Memo::new(move |_| favorites.get().into_iter().collect()),
            player,
            current: Memo::new(move |_| player.with(|now| Some(now.track.as_ref()?.key()))),
            playing: Memo::new(move |_| player.with(|now| now.status == PlayerStatus::Playing)),
            queue: RwSignal::new(Arc::default()),
            version: RwSignal::new(String::new()),
            is_phone: RwSignal::new(false),
            notice: RwSignal::new(None),
            pages: RwSignal::new(vec![Page::Home]),
            player_open: RwSignal::new(false),
            library_shows_albums: RwSignal::new(false),
            home_search: RwSignal::new(String::new()),
            songs_search: RwSignal::new(String::new()),
            quick_picks_seed: RwSignal::new(random_seed()),
        };
        bridge::listen(events::PLAYER, move |now: PlayerState| app.player.set(now));
        bridge::listen(events::LIBRARY, move |now: LibraryState| {
            app.library.maybe_update(|library| {
                let changed = *library != now;
                *library = now;
                changed
            });
        });
        bridge::listen(events::NOTICE, move |notice| app.show(notice));

        let revision = Memo::new(move |_| player.with(|now| now.queue_revision));
        Effect::new(move || {
            revision.get();
            app.request("queue", NoArguments {}, move |queue| {
                app.queue.set(Arc::new(queue))
            });
        });
        // With nothing to play, the player has nothing to show.
        Effect::new(move || {
            if app.current.with(Option::is_none) {
                app.player_open.set(false);
            }
        });
        app.request("start", NoArguments {}, move |state: StartState| {
            app.settings.set(state.settings);
            app.favorites.set(state.favorites);
            app.library.set(state.library);
            app.player.set(state.player);
            app.version.set(state.version);
            app.is_phone.set(state.is_phone);
            if state.is_phone {
                bridge::on_back_button(move || app.go_back_or_leave());
            }
            app.started.set(true);
        });
        app
    }

    // --- Requests ---

    /// Runs a command, then `then` with its answer. Problems are shown to the user.
    pub fn request<T: DeserializeOwned + 'static>(
        self,
        command: &'static str,
        arguments: impl Serialize + 'static,
        then: impl FnOnce(T) + 'static,
    ) {
        spawn_local(async move {
            match bridge::call(command, &arguments).await {
                Ok(answer) => then(answer),
                Err(text) => {
                    let is_error = true;
                    self.show(Notice { text, is_error });
                }
            }
        });
    }

    /// Plays `songs`, beginning with the one at `start`.
    pub fn play(self, songs: &[Track], start: usize) {
        #[derive(Serialize)]
        struct Play {
            keys: Vec<TrackKey>,
            start: usize,
        }
        let keys = songs.iter().map(Track::key).collect();
        self.request("play", Play { keys, start }, |()| {});
    }

    /// What tapping a song does: play it or, if it is playing already, show the player.
    /// On phones the player opens either way, as there is little else to see.
    pub fn choose(self, songs: &[Track], index: usize) {
        let Some(song) = songs.get(index) else { return };
        let is_current = self.current.get_untracked() == Some(song.key());
        if !is_current {
            self.play(songs, index);
        }
        if is_current || is_narrow() {
            self.player_open.set(true);
        }
    }

    pub fn shuffle_all(self) {
        let songs = self.songs.get_untracked();
        self.control(PlayerCommand::Shuffle(true));
        self.play(
            &songs,
            (js_sys::Math::random() * songs.len() as f64) as usize,
        );
    }

    pub fn control(self, command: PlayerCommand) {
        #[derive(Serialize)]
        struct Control {
            command: PlayerCommand,
        }
        self.request("control", Control { command }, |()| {});
    }

    pub fn play_or_pause(self) {
        self.control(if self.playing.get_untracked() {
            PlayerCommand::Pause
        } else {
            PlayerCommand::Resume
        });
    }

    pub fn is_favorite(self, key: &TrackKey) -> bool {
        self.favorite_set.with(|favorites| favorites.contains(key))
    }

    pub fn toggle_favorite(self, key: TrackKey) {
        #[derive(Serialize)]
        struct Toggle {
            key: TrackKey,
        }
        self.request("toggle_favorite", Toggle { key }, move |favorites| {
            self.favorites.set(favorites);
        });
    }

    /// Applies a change at once and saves it.
    pub fn change_settings(self, change: impl FnOnce(&mut Settings)) {
        #[derive(Serialize)]
        struct Save {
            settings: Settings,
        }
        self.settings.update(change);
        let settings = self.settings.get_untracked();
        self.request(
            "save_settings",
            Save {
                settings: settings.clone(),
            },
            move |saved| {
                // Unless the user has changed something else in the meantime.
                if self.settings.with_untracked(|now| *now == settings) {
                    self.settings.set(saved);
                }
            },
        );
    }

    pub fn rescan(self) {
        self.request("rescan", NoArguments {}, |()| {});
    }

    /// Shows the phone's question for permission to see its songs.
    pub fn ask_for_songs(self) {
        self.request("ask_for_songs", NoArguments {}, |()| {});
    }

    pub fn open_project_page(self) {
        self.request("open_project_page", NoArguments {}, |()| {});
    }

    pub fn add_folder(self) {
        self.request(
            "pick_folder",
            NoArguments {},
            move |folder: Option<String>| {
                if let Some(folder) = folder {
                    self.change_settings(|settings| settings.music_paths.push(folder));
                }
            },
        );
    }

    // --- Pages ---

    pub fn page(self) -> Page {
        self.pages
            .with(|pages| pages.last().cloned().unwrap_or(Page::Home))
    }

    /// The main page that the open page belongs to.
    pub fn section(self) -> Page {
        self.pages
            .with(|pages| pages.first().cloned().unwrap_or(Page::Home))
    }

    /// Goes to a main page.
    pub fn show_section(self, page: Page) {
        self.pages.set(vec![page]);
        self.player_open.set(false);
    }

    /// Opens a page that has a way back. A double tap opens it once.
    pub fn open(self, page: Page) {
        if self
            .pages
            .with_untracked(|pages| pages.last() != Some(&page))
        {
            self.pages.update(|pages| pages.push(page));
        }
    }

    /// Goes from the player to speed and pitch. Going back opens the player again.
    pub fn open_effects(self) {
        self.open(Page::Effects { from_player: true });
        self.player_open.set(false);
    }

    pub fn can_go_back(self) -> bool {
        self.pages.with(|pages| pages.len() > 1)
    }

    pub fn go_back(self) {
        if self.pages.with_untracked(|pages| pages.len() < 2) {
            return;
        }
        let left = self.pages.try_update(Vec::pop).flatten();
        let has_song = self.current.with_untracked(Option::is_some);
        if has_song && left == Some(Page::Effects { from_player: true }) {
            self.player_open.set(true);
        }
    }

    /// What people expect from a phone's Back button: from the player to the page behind it,
    /// from page to page, out of a search, to Home and then out of the app.
    fn go_back_or_leave(self) {
        if self.player_open.get_untracked() {
            self.player_open.set(false);
        } else if self.pages.with_untracked(|pages| pages.len() > 1) {
            self.go_back();
        } else {
            let section = untrack(|| self.section());
            let search = match section {
                Page::Home => Some(self.home_search),
                Page::Songs => Some(self.songs_search),
                _ => None,
            };
            if let Some(search) = search.filter(|text| !text.read_untracked().is_empty()) {
                search.set(String::new());
            } else if section != Page::Home {
                self.show_section(Page::Home);
            } else {
                self.request("leave", NoArguments {}, |()| {});
            }
        }
    }

    fn show(self, notice: Notice) {
        self.notice.set(Some(notice.clone()));
        set_timeout(
            move || {
                // A newer message gets its own time.
                if self.notice.with_untracked(|shown| *shown == Some(notice)) {
                    self.notice.set(None);
                }
            },
            NOTICE_TIME,
        );
    }
}

/// Matches the width in `style.css` below which the layout is for phones.
pub fn is_narrow() -> bool {
    window()
        .inner_width()
        .ok()
        .and_then(|width| width.as_f64())
        .is_some_and(|width| width < 800.0)
}
