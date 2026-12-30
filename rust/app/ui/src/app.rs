//! Everything the screens share.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde::de::DeserializeOwned;
use zofio_core::ipc::{
    LibraryState, Notice, OutsidePage, PlayerCommand, PlayerState, PlayerStatus, QueueEntry,
    StartState, events,
};
use zofio_core::youtube::{OnlineHome, Playlist, SearchKind};
use zofio_core::{Settings, Source, Track, TrackKey, library};

use crate::bridge;
use crate::online::Online;

pub type Songs = Arc<Vec<Track>>;

const NOTICE_TIME: Duration = Duration::from_secs(5);
/// How long to wait for the next letter before searching online.
const TYPING_TIME: Duration = Duration::from_millis(400);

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
    /// On YouTube Music.
    Playlist(Playlist),
}

/// Something that comes from the internet.
#[derive(Debug, Clone, PartialEq)]
pub enum Loading<T> {
    Waiting,
    Done(T),
    /// With the reason, for the user.
    Failed(String),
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
    pub favorites: RwSignal<Vec<Track>>,
    favorite_set: Memo<HashSet<TrackKey>>,
    /// What plays, whether online or from the device.
    pub player: RwSignal<PlayerState>,
    pub online: Online,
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
    pub home: RwSignal<Loading<OnlineHome>>,
    /// Online songs like one that the user knows.
    pub picks: RwSignal<Songs>,
    pub search_kind: RwSignal<SearchKind>,
    pub results: RwSignal<Loading<Songs>>,
    /// Counts the searches, because an older one may be answered later.
    searches: StoredValue<u32>,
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
        let online = Online::new();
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
            favorite_set: Memo::new(move |_| {
                favorites.with(|favorites| favorites.iter().map(Track::key).collect())
            }),
            player,
            online,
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
            home: RwSignal::new(Loading::Waiting),
            picks: RwSignal::new(Songs::default()),
            search_kind: RwSignal::new(SearchKind::Songs),
            results: RwSignal::new(Loading::Waiting),
            searches: StoredValue::new(0),
        };
        bridge::listen(events::PLAYER, move |now: PlayerState| {
            if online.is_active.get_untracked() {
                return;
            }
            if now.track.is_none() {
                app.player_open.set(false);
            }
            app.player.set(now);
        });
        bridge::listen(events::LIBRARY, move |now: LibraryState| {
            app.library.maybe_update(|library| {
                let changed = *library != now;
                *library = now;
                changed
            });
        });
        bridge::listen(events::NOTICE, move |notice| app.show(notice));

        let revision = Memo::new(move |_| {
            let revision = player.with(|now| now.queue_revision);
            (online.is_active.get(), revision)
        });
        Effect::new(move || {
            if revision.get().0 {
                let entries = online.player.with_value(|player| player.entries());
                app.queue.set(Arc::new(entries));
                return;
            }
            app.request("queue", NoArguments {}, move |queue| {
                if !online.is_active.get_untracked() {
                    app.queue.set(Arc::new(queue));
                }
            });
        });
        app.connect_online();
        app.request("start", NoArguments {}, move |state: StartState| {
            app.settings.set(state.settings);
            app.favorites.set(state.favorites);
            app.library.set(state.library);
            app.player.set(state.player);
            app.version.set(state.version);
            app.is_phone.set(state.is_phone);
            app.online.page.set(state.player_page);
            if state.is_phone {
                bridge::on_back_button(move || app.go_back_or_leave());
            }
            app.started.set(true);
            app.load_home();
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

    /// Plays `songs`, beginning with the one at `start`. Songs on the device and online songs
    /// play in different ways, so only those of the same kind follow.
    pub fn play(self, songs: &[Track], start: usize) {
        let Some(first) = songs.get(start) else {
            return;
        };
        let is_online = first.is_online();
        let of_kind = |songs: &[Track]| -> Vec<Track> {
            let songs = songs.iter().filter(|song| song.is_online() == is_online);
            songs.cloned().collect()
        };
        let start = of_kind(&songs[..start]).len();
        let songs = of_kind(songs);
        if is_online {
            self.play_online(songs, start);
        } else {
            self.stop_online();
            self.play_from_device(&songs, start);
        }
    }

    fn play_from_device(self, songs: &[Track], start: usize) {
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
        self.stop_online();
        self.control(PlayerCommand::Shuffle(true));
        self.play(
            &songs,
            (js_sys::Math::random() * songs.len() as f64) as usize,
        );
    }

    pub fn control(self, command: PlayerCommand) {
        if self.online.is_active.get_untracked() {
            self.control_online(command);
        } else {
            self.control_device(command);
        }
    }

    fn control_device(self, command: PlayerCommand) {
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

    pub fn toggle_favorite(self, track: Track) {
        #[derive(Serialize)]
        struct Toggle {
            track: Track,
        }
        self.request("toggle_favorite", Toggle { track }, move |favorites| {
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

    /// Opens a page in the browser.
    pub fn open_outside(self, page: OutsidePage) {
        #[derive(Serialize)]
        struct Open {
            page: OutsidePage,
        }
        self.request("open_outside", Open { page }, |()| {});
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

    // --- Online ---

    fn connect_online(self) {
        let online = self.online;
        online.listen(move |message| {
            let reaction = online
                .player
                .try_update_value(|player| player.hear(message));
            let Some(reaction) = reaction.filter(|_| online.is_active.get_untracked()) else {
                return;
            };
            online.send(reaction.command);
            self.show_online();
            if let Some((text, is_error)) = reaction.notice {
                self.show(Notice { text, is_error });
            }
        });
        // YouTube's songs may only play where they can be seen.
        let was_paused = StoredValue::new(false);
        let _ = window_event_listener_untyped("visibilitychange", move |_| {
            if !self.is_phone.get_untracked() || !online.is_active.get_untracked() {
                return;
            }
            if document().hidden() {
                was_paused.set_value(self.playing.get_untracked());
                self.control_online(PlayerCommand::Pause);
            } else if was_paused.get_value() {
                was_paused.set_value(false);
                self.show(Notice {
                    text: "Online songs pause while ZOFIO is not on the screen.".to_owned(),
                    is_error: false,
                });
            }
        });
        let _ = window_event_listener(leptos::ev::online, move |_| {
            if matches!(self.home.get_untracked(), Loading::Failed(_)) {
                self.load_home();
            }
        });
        // Searches a moment after the last letter.
        let wanted = Memo::new(move |_| {
            let text = self.home_search.with(|text| text.trim().to_owned());
            (text, self.search_kind.get())
        });
        let waiting = StoredValue::new(None::<TimeoutHandle>);
        Effect::new(move || {
            let (text, _) = wanted.get();
            if let Some(waiting) = waiting.get_value() {
                waiting.clear();
            }
            self.searches.update_value(|number| *number += 1);
            self.results.set(Loading::Waiting);
            if !text.is_empty() {
                let search = set_timeout_with_handle(move || self.search_again(), TYPING_TIME);
                waiting.set_value(search.ok());
            }
        });
    }

    fn play_online(self, songs: Vec<Track>, start: usize) {
        let online = self.online;
        if online.page.with_untracked(Option::is_none) {
            let text = "Online songs cannot be played on this device.".to_owned();
            let is_error = true;
            self.show(Notice { text, is_error });
            return;
        }
        let command = online
            .player
            .try_update_value(|player| player.play(songs, start, random_seed()));
        online.send(command.flatten());
        online.extended.set_value(None);
        if !online.is_active.get_untracked() {
            online.is_active.set(true);
            self.control_device(PlayerCommand::Stop);
        }
        self.show_online();
    }

    fn control_online(self, command: PlayerCommand) {
        if command == PlayerCommand::Stop {
            self.player_open.set(false);
            self.stop_online();
            return;
        }
        let command = self
            .online
            .player
            .try_update_value(|player| player.control(command, random_seed()));
        self.online.send(command.flatten());
        self.show_online();
    }

    fn stop_online(self) {
        let online = self.online;
        if !online.is_active.get_untracked() {
            return;
        }
        let command = online
            .player
            .try_update_value(|player| player.control(PlayerCommand::Stop, 0));
        online.send(command.flatten());
        online.is_active.set(false);
        self.player.set(PlayerState::default());
    }

    /// Shows what the online player does now, and finds similar songs before its queue ends.
    fn show_online(self) {
        #[derive(Serialize)]
        struct Similar {
            video: String,
        }
        let online = self.online;
        let (state, last) = online
            .player
            .with_value(|player| (player.state(), player.needs_more().map(str::to_owned)));
        self.player.set(state);
        let Some(video) = last.filter(|last| online.extended.get_value().as_ref() != Some(last))
        else {
            return;
        };
        online.extended.set_value(Some(video.clone()));
        spawn_local(async move {
            let request = Similar {
                video: video.clone(),
            };
            // Without an answer the music just ends after this song.
            if let Ok(songs) = bridge::call("online_similar", &request).await {
                online
                    .player
                    .update_value(|player| player.extend(&video, songs, random_seed()));
                if online.is_active.get_untracked() {
                    self.show_online();
                }
            }
        });
    }

    pub fn load_home(self) {
        self.home.set(Loading::Waiting);
        spawn_local(async move {
            let home = bridge::call("online_home", &NoArguments {}).await;
            self.home
                .set(home.map_or_else(Loading::Failed, Loading::Done));
            if self.picks.with_untracked(|picks| picks.is_empty()) {
                self.pick_again();
            }
        });
    }

    /// Fills the quick picks with songs like one of the favorites, or like one of the hits.
    pub fn pick_again(self) {
        #[derive(Serialize)]
        struct Similar {
            video: String,
        }
        let any = |songs: &[Track]| {
            let online: Vec<&String> = songs
                .iter()
                .filter_map(|song| match &song.source {
                    Source::Online { video_id } => Some(video_id),
                    _ => None,
                })
                .collect();
            let index = (js_sys::Math::random() * online.len() as f64) as usize;
            online.get(index).map(|video| (*video).clone())
        };
        let video = self
            .favorites
            .with_untracked(|songs| any(songs))
            .or_else(|| {
                self.home.with_untracked(|home| match home {
                    Loading::Done(home) => any(&home.hits),
                    _ => None,
                })
            });
        let Some(video) = video else { return };
        spawn_local(async move {
            if let Ok(songs) = bridge::call("online_similar", &Similar { video }).await {
                self.picks.set(songs);
            }
        });
    }

    /// Searches online for what is in Home's search box.
    pub fn search_again(self) {
        #[derive(Serialize)]
        struct Search {
            text: String,
            kind: SearchKind,
        }
        let text = self
            .home_search
            .with_untracked(|text| text.trim().to_owned());
        let kind = self.search_kind.get_untracked();
        let number = self.searches.get_value() + 1;
        self.searches.set_value(number);
        self.results.set(Loading::Waiting);
        spawn_local(async move {
            let songs = bridge::call("online_search", &Search { text, kind }).await;
            if self.searches.get_value() == number {
                self.results
                    .set(songs.map_or_else(Loading::Failed, Loading::Done));
            }
        });
    }

    pub fn load_playlist(self, id: &str, into: RwSignal<Loading<Songs>>) {
        #[derive(Serialize)]
        struct Open {
            id: String,
        }
        let id = id.to_owned();
        into.set(Loading::Waiting);
        spawn_local(async move {
            let songs = bridge::call("online_playlist", &Open { id }).await;
            // The page may be closed by now.
            let _ = into.try_set(songs.map_or_else(Loading::Failed, Loading::Done));
        });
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
