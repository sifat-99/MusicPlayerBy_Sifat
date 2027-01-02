//! Everything the screens share.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde::de::DeserializeOwned;
use zofio_core::ipc::{
    GoogleClient, LibraryState, Login, Notice, OnlineSongs, OutsidePage, PlayerCommand,
    PlayerState, PlayerStatus, Progress, QueueEntry, StartState, events,
};
use zofio_core::radio::StationChoice;
use zofio_core::youtube::{
    FrameEvent, Genre, Mix, OnlineHome, OnlinePlaylist, SearchKind, Shelf, playlist_id,
};
use zofio_core::{Listening, Playlist, Session, Settings, Track, TrackKey, library};

use crate::bridge;
use crate::color::Mood;
use crate::online::Online;
use crate::sheet::Sheet;
use crate::stage::Stage;

pub type Songs = Arc<Vec<Track>>;

const NOTICE_TIME: Duration = Duration::from_secs(4);
/// How long to wait for the next letter before searching online.
pub const TYPING_TIME: Duration = Duration::from_millis(350);
/// How long pages take to leave. Also in `style.css`.
const LEAVE_TIME: Duration = Duration::from_millis(280);
/// How often the position in an online song is saved.
const SAVE_TIME: Duration = Duration::from_secs(10);
/// How many searches are remembered.
const MAX_SEARCHES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Search,
    Library,
}

/// A page on top of a tab's main page.
#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    // On YouTube Music.
    Genre(Genre),
    Mix(Mix),
    /// One of the user's playlists there, after they have logged in.
    AccountPlaylist(OnlinePlaylist),
    /// The number of one of the choices in `radio.rs`.
    Radio(usize),
    // The user's own.
    Favorites,
    Recent,
    Playlist(i64),
    // On this device.
    Songs,
    Artists,
    Albums,
    Folders,
    Folder(String),
    Artist(Option<String>),
    /// The album that contains this track.
    Album(TrackKey),
    Settings,
    Effects,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenPage {
    pub id: u32,
    pub tab: Tab,
    pub page: Page,
    /// It is gone for the user, but still moves out of sight.
    pub is_leaving: bool,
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
    pub playlists: RwSignal<Vec<Playlist>>,
    /// Newest first.
    pub recent: RwSignal<Vec<Track>>,
    /// What plays, whether online or from the device.
    pub player: RwSignal<PlayerState>,
    pub online: Online,
    pub track: Memo<Option<Track>>,
    pub current: Memo<Option<TrackKey>>,
    /// Whether a radio station is chosen.
    pub is_radio: Memo<bool>,
    pub playing: Memo<bool>,
    /// In the order it plays.
    pub queue: RwSignal<Arc<Vec<QueueEntry>>>,
    /// When playback will pause, in milliseconds since 1970.
    pub sleep_at: RwSignal<Option<f64>>,
    pub version: RwSignal<String>,
    pub is_phone: RwSignal<bool>,
    /// Whether the window has room for the layout with a sidebar.
    pub is_wide: RwSignal<bool>,
    pub notice: RwSignal<Option<Notice>>,

    pub tab: RwSignal<Tab>,
    /// The open pages of all tabs, the newest last.
    pub pages: RwSignal<Vec<OpenPage>>,
    next_page: StoredValue<u32>,
    pub player_open: RwSignal<bool>,
    pub sheet: RwSignal<Option<Sheet>>,
    pub stage: Stage,
    pub mood: RwSignal<Mood>,

    pub home: RwSignal<Loading<OnlineHome>>,
    /// Songs that the user may like, by everything that they play.
    pub for_you: RwSignal<Songs>,
    /// Online songs like one that the user knows.
    pub picks: RwSignal<Songs>,
    pub search: RwSignal<String>,
    /// Whether to look for music videos, if the settings allow that.
    pub wants_videos: RwSignal<bool>,
    pub results: RwSignal<Loading<Songs>>,
    pub past_searches: RwSignal<Vec<String>>,
    /// Counts the searches, because an older one may be answered later.
    searches: StoredValue<u32>,

    pub login: RwSignal<Login>,
    /// Whether a login waits for the user.
    pub is_logging_in: RwSignal<bool>,
    /// What was typed for a login that has not worked yet: the client ID and the secret.
    pub typed_client: (RwSignal<String>, RwSignal<String>),
    /// Whether a playlist is being saved from YouTube.
    pub is_saving: RwSignal<bool>,
    /// How far the search for the songs of a playlist is.
    pub progress: RwSignal<Option<Progress>>,
}

pub fn random_seed() -> u64 {
    js_sys::Math::random().to_bits()
}

pub fn random_index(length: usize) -> usize {
    (js_sys::Math::random() * length as f64) as usize
}

pub fn use_app() -> App {
    expect_context()
}

/// Matches the width in `style.css` from which there is a sidebar.
fn is_wide() -> bool {
    let width = window().inner_width().ok().and_then(|width| width.as_f64());
    width.is_some_and(|width| width >= 800.0)
}

impl App {
    /// Connects to the background part. Call once, at the start.
    pub fn start() -> Self {
        let library = RwSignal::new(LibraryState::default());
        let settings = RwSignal::new(Settings::default());
        let favorites = RwSignal::new(Vec::new());
        let player = RwSignal::new(PlayerState::default());
        let online = Online::new();
        let track = Memo::new(move |_| player.with(|now| now.track.clone()));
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
            playlists: RwSignal::new(Vec::new()),
            recent: RwSignal::new(Vec::new()),
            player,
            online,
            track,
            current: Memo::new(move |_| track.with(|track| track.as_ref().map(Track::key))),
            is_radio: Memo::new(move |_| player.with(|now| now.on_air.is_some())),
            playing: Memo::new(move |_| player.with(|now| now.status == PlayerStatus::Playing)),
            queue: RwSignal::new(Arc::default()),
            sleep_at: RwSignal::new(None),
            version: RwSignal::new(String::new()),
            is_phone: RwSignal::new(false),
            is_wide: RwSignal::new(is_wide()),
            notice: RwSignal::new(None),
            tab: RwSignal::new(Tab::Home),
            pages: RwSignal::new(Vec::new()),
            next_page: StoredValue::new(0),
            player_open: RwSignal::new(false),
            sheet: RwSignal::new(None),
            stage: Stage::new(),
            mood: RwSignal::new(Mood::of_color(Settings::default().accent_color)),
            home: RwSignal::new(Loading::Waiting),
            for_you: RwSignal::new(Songs::default()),
            picks: RwSignal::new(Songs::default()),
            search: RwSignal::new(String::new()),
            wants_videos: RwSignal::new(false),
            results: RwSignal::new(Loading::Waiting),
            past_searches: RwSignal::new(bridge::remembered("searches").unwrap_or_default()),
            searches: StoredValue::new(0),
            login: RwSignal::new(Login::default()),
            is_logging_in: RwSignal::new(false),
            typed_client: (RwSignal::default(), RwSignal::default()),
            is_saving: RwSignal::new(false),
            progress: RwSignal::new(None),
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
        bridge::listen(events::RECENT, move |recent| app.recent.set(recent));
        bridge::listen(events::PROGRESS, move |now| app.progress.set(Some(now)));
        let _ = window_event_listener(leptos::ev::resize, move |_| {
            if app.is_wide.get_untracked() != is_wide() {
                app.is_wide.set(is_wide());
            }
        });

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
        app.follow_mood();
        app.connect_online();
        app.keep_online_session();
        app.request("start", NoArguments {}, move |state: StartState| {
            app.settings.set(state.settings);
            app.favorites.set(state.favorites);
            app.playlists.set(state.playlists);
            app.recent.set(state.recent);
            app.library.set(state.library);
            app.player.set(state.player);
            app.version.set(state.version);
            app.is_phone.set(state.is_phone);
            app.online.page.set(state.player_page);
            if let Some(session) = state.online_session {
                app.online
                    .player
                    .update_value(|player| player.restore(session));
                app.online.is_active.set(true);
                app.show_online();
            }
            if state.is_phone {
                bridge::on_back_button(move || app.go_back_or_leave());
            }
            app.login.set(state.login);
            app.started.set(true);
            let has_home = state.home.is_some();
            if let Some(home) = state.home {
                app.home.set(Loading::Done(home));
                app.pick_again();
            }
            if !(has_home && state.is_home_fresh) {
                app.load_home();
            }
            app.choose_for_you(false);
            app.refresh_login();
        });
        app
    }

    /// Takes the app's colours from the cover of each song.
    fn follow_mood(self) {
        let wanted = Memo::new(move |_| {
            let (from_cover, color) = self
                .settings
                .with(|settings| (settings.cover_colors, settings.accent_color));
            let artwork = self.track.with(|track| track.as_ref()?.artwork.clone());
            (artwork.filter(|_| from_cover), color)
        });
        Effect::new(move || {
            let (artwork, color) = wanted.get();
            let Some(address) = artwork.and_then(|artwork| bridge::picture(&artwork, 60)) else {
                self.mood.set(Mood::of_color(color));
                return;
            };
            spawn_local(async move {
                let mood = bridge::read_pixels(&address)
                    .await
                    .map_or(Mood::of_color(color), |pixels| Mood::of_picture(&pixels));
                // Another song may have come in the meantime.
                let (artwork, _) = wanted.get_untracked();
                let now = artwork.and_then(|artwork| bridge::picture(&artwork, 60));
                if now.as_ref() == Some(&address) {
                    self.mood.set(mood);
                }
            });
        });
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

    /// Asks for something from the internet, and puts the answer or the reason why there is
    /// none into `into`.
    fn fetch<T: DeserializeOwned + Send + Sync + 'static>(
        command: &'static str,
        arguments: impl Serialize + 'static,
        into: RwSignal<Loading<T>>,
    ) {
        into.set(Loading::Waiting);
        spawn_local(async move {
            let answer = bridge::call(command, &arguments).await;
            // The page may be closed by now.
            let _ = into.try_set(answer.map_or_else(Loading::Failed, Loading::Done));
        });
    }

    /// Plays `songs`, beginning with the one at `start`. Songs on the device, online songs and
    /// radio stations play in different ways, so only those of the same kind follow.
    pub fn play(self, songs: &[Track], start: usize) {
        let Some(first) = songs.get(start) else {
            return;
        };
        let is_online = first.is_online();
        let is_station = first.is_station();
        let of_kind = |songs: &[Track]| -> Vec<Track> {
            let songs = songs.iter().filter(|song| song.goes_with(first));
            songs.cloned().collect()
        };
        let start = of_kind(&songs[..start]).len();
        let songs = of_kind(songs);
        if is_online {
            self.play_online(songs, start);
        } else {
            self.stop_online();
            if is_station {
                self.play_stations(songs, start);
            } else {
                self.play_from_device(&songs, start);
            }
        }
    }

    fn play_stations(self, stations: Vec<Track>, start: usize) {
        #[derive(Serialize)]
        struct Play {
            stations: Vec<Track>,
            start: usize,
        }
        self.request("play_stations", Play { stations, start }, |()| {});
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
    pub fn choose(self, songs: &[Track], index: usize) {
        let Some(song) = songs.get(index) else { return };
        if self.current.get_untracked() == Some(song.key()) {
            self.player_open.set(true);
        } else {
            self.play(songs, index);
        }
    }

    /// Plays all songs, in order or not.
    pub fn play_all(self, songs: &[Track], shuffle: bool) {
        let start = if shuffle {
            random_index(songs.len())
        } else {
            0
        };
        let Some(first) = songs.get(start) else {
            return;
        };
        if first.is_online() {
            let command = PlayerCommand::Shuffle(shuffle);
            self.online
                .player
                .update_value(|player| drop(player.control(command, random_seed())));
        } else {
            self.control_device(PlayerCommand::Shuffle(shuffle));
        }
        self.play(songs, start);
    }

    /// Adds songs after the current one, or at the end of the queue.
    pub fn enqueue(self, songs: Vec<Track>, is_next: bool) {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Enqueue {
            keys: Vec<TrackKey>,
            is_next: bool,
        }
        let Some(first) = songs.first() else { return };
        match self.track.get_untracked() {
            None => return self.play(&songs, 0),
            Some(now) if now.is_station() => {
                return self.tell(
                    "Nothing can follow a radio station. Play a song first.",
                    true,
                );
            }
            Some(now) if !now.goes_with(first) => {
                return self.tell(
                    "Online songs and songs on this device cannot be in one queue.",
                    true,
                );
            }
            Some(now) if now.is_online() => {
                self.online
                    .player
                    .update_value(|player| player.enqueue(songs, is_next, random_seed()));
                self.show_online();
            }
            Some(_) => {
                let keys = songs.iter().map(Track::key).collect();
                self.request("enqueue", Enqueue { keys, is_next }, |()| {});
            }
        }
        let text = if is_next {
            "Plays next"
        } else {
            "Added to the queue"
        };
        self.tell(text, false);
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

    /// Pauses after this time. `None` forgets about it.
    pub fn sleep_after(self, minutes: Option<u32>) {
        #[derive(Serialize)]
        struct Sleep {
            minutes: Option<u32>,
        }
        // The background part pauses songs on the device, also while nobody looks.
        self.request("sleep_after", Sleep { minutes }, |()| {});
        let end = minutes.map(|minutes| js_sys::Date::now() + f64::from(minutes) * 60_000.0);
        self.sleep_at.set(end);
        let Some(minutes) = minutes else { return };
        self.tell(&format!("Pauses in {minutes} minutes"), false);
        set_timeout(
            move || {
                if self.sleep_at.get_untracked() == end {
                    self.sleep_at.set(None);
                    if self.playing.get_untracked() {
                        self.control(PlayerCommand::Pause);
                    }
                }
            },
            Duration::from_secs(u64::from(minutes) * 60),
        );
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

    pub fn add_playlist(self, name: String, tracks: Vec<Track>) {
        #[derive(Serialize)]
        struct Add {
            name: String,
            tracks: Vec<Track>,
        }
        let text = format!("{name} is ready");
        self.request("add_playlist", Add { name, tracks }, move |playlists| {
            self.playlists.set(playlists);
            self.tell(&text, false);
        });
    }

    /// Changes one of the user's playlists.
    pub fn change_playlist(self, id: i64, change: impl FnOnce(&mut Playlist)) {
        #[derive(Serialize)]
        struct Save {
            playlist: Playlist,
        }
        let playlist = self
            .playlists
            .with_untracked(|playlists| playlists.iter().find(|list| list.id == id).cloned());
        let Some(mut playlist) = playlist else { return };
        change(&mut playlist);
        self.request("save_playlist", Save { playlist }, move |playlists| {
            self.playlists.set(playlists);
        });
    }

    pub fn delete_playlist(self, id: i64) {
        #[derive(Serialize)]
        struct Delete {
            id: i64,
        }
        self.request("delete_playlist", Delete { id }, move |playlists| {
            self.playlists.set(playlists);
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
            let is_seen = matches!(
                message.event,
                FrameEvent::Playing | FrameEvent::Paused | FrameEvent::Waiting
            );
            let reaction = online
                .player
                .try_update_value(|player| player.hear(message));
            let Some(reaction) = reaction.filter(|_| online.is_active.get_untracked()) else {
                return;
            };
            if is_seen {
                online.has_picture.set(true);
            }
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
                self.save_online_progress();
            } else if was_paused.get_value() {
                was_paused.set_value(false);
                self.tell(
                    "Online songs pause while ZOFIO is not on the screen.",
                    false,
                );
            }
        });
        let _ = window_event_listener(leptos::ev::online, move |_| {
            if matches!(self.home.get_untracked(), Loading::Failed(_)) {
                self.load_home();
            }
        });
        // Searches a moment after the last letter.
        let wanted = Memo::new(move |_| {
            let text = self.search.with(|text| text.trim().to_owned());
            (text, self.search_kind())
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
            return self.tell("Online songs cannot be played on this device.", true);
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
        online.is_loaded.set(false);
        self.player.set(PlayerState::default());
    }

    /// Shows what the online player does now, and finds similar songs before its queue ends.
    fn show_online(self) {
        #[derive(Serialize)]
        struct Similar {
            track: Track,
        }
        let online = self.online;
        let (state, is_loaded, last) = online.player.with_value(|player| {
            let last = player.needs_more().map(str::to_owned);
            (player.state(), player.is_loaded(), last)
        });
        let track = state.track.clone();
        if online.is_loaded.get_untracked() != is_loaded {
            online.is_loaded.set(is_loaded);
        }
        self.player.set(state);
        let last = last
            .filter(|last| is_loaded && online.extended.get_value().as_ref() != Some(last))
            .zip(track);
        let Some((video, track)) = last else { return };
        online.extended.set_value(Some(video.clone()));
        spawn_local(async move {
            // Without an answer the music just ends after this song.
            if let Ok(songs) = bridge::call("online_similar", &Similar { track }).await {
                online
                    .player
                    .update_value(|player| player.extend(&video, songs, random_seed()));
                if online.is_active.get_untracked() {
                    self.show_online();
                }
            }
        });
    }

    /// Lets the background part remember what plays online, for the next start.
    fn keep_online_session(self) {
        #[derive(Serialize)]
        struct Save {
            session: Option<Session>,
        }
        #[derive(Serialize)]
        struct Played {
            track: Track,
        }
        let online = self.online;
        let queue = Memo::new(move |_| {
            self.player.with(|now| {
                let choices = (now.queue_revision, now.shuffle, now.repeat);
                (online.is_active.get(), choices)
            })
        });
        Effect::watch(
            move || queue.get(),
            move |_, before, _| {
                let session = online.player.with_value(|player| player.session());
                // While songs on the device play, the background part saves those.
                if session.is_some() || before.is_some_and(|(was_online, _)| *was_online) {
                    self.request("save_online_session", Save { session }, |()| {});
                }
            },
            false,
        );
        let place = Memo::new(move |_| self.player.with(|now| (now.place, now.status)));
        Effect::watch(
            move || place.get(),
            move |_, _, _| self.save_online_progress(),
            false,
        );
        set_interval(
            move || {
                if self.playing.get_untracked() {
                    self.save_online_progress();
                }
            },
            SAVE_TIME,
        );
        let listening = StoredValue::new(Listening::default());
        Effect::new(move || {
            if !online.is_active.get() {
                return;
            }
            let song = self
                .player
                .with(|now| listening.try_update_value(|listening| listening.hear(now)));
            if let Some(track) = song.flatten() {
                self.request("played_online", Played { track }, move |()| {
                    if self.for_you.with_untracked(|songs| songs.is_empty()) {
                        self.choose_for_you(false);
                    }
                });
            }
        });
    }

    fn save_online_progress(self) {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Save {
            place: usize,
            position_ms: u64,
        }
        if self.online.is_active.get_untracked() {
            let (place, position_ms) = self
                .player
                .with_untracked(|now| (now.place, now.position_ms));
            let save = Save { place, position_ms };
            self.request("save_online_progress", save, |()| {});
        }
    }

    /// Gets a new Home. Until it is there, the old one stays.
    pub fn load_home(self) {
        let has_home = matches!(self.home.get_untracked(), Loading::Done(_));
        if !has_home {
            self.home.set(Loading::Waiting);
        }
        spawn_local(async move {
            match bridge::call("online_home", &NoArguments {}).await {
                Ok(home) => self.home.set(Loading::Done(home)),
                Err(_) if has_home => {}
                Err(text) => self.home.set(Loading::Failed(text)),
            }
            if self.picks.with_untracked(|picks| picks.is_empty()) {
                self.pick_again();
            }
        });
    }

    /// Fills the quick picks with songs like one that was played or is a favorite, or like one
    /// of the popular songs.
    pub fn pick_again(self) {
        #[derive(Serialize)]
        struct Similar {
            track: Track,
        }
        let mut known = self.recent.get_untracked();
        known.extend(self.favorites.get_untracked());
        known.retain(Track::is_online);
        if known.is_empty()
            && let Loading::Done(home) = self.home.get_untracked()
        {
            known = home.popular;
        }
        if known.is_empty() {
            return;
        }
        let track = known.swap_remove(random_index(known.len()));
        spawn_local(async move {
            if let Ok(songs) = bridge::call("online_similar", &Similar { track }).await {
                self.picks.set(songs);
            }
        });
    }

    /// Fills "For you". It stays the same for a day, unless the user wants `other` songs.
    pub fn choose_for_you(self, other: bool) {
        #[derive(Serialize)]
        struct Choose {
            other: bool,
        }
        spawn_local(async move {
            match bridge::call("for_you", &Choose { other }).await {
                Ok(songs) => self.for_you.set(songs),
                Err(text) if other => self.tell(&text, true),
                // Home says it already when nothing can be reached.
                Err(_) => {}
            }
        });
    }

    fn search_kind(self) -> SearchKind {
        let is_allowed = self.settings.with(|settings| settings.music_videos);
        if is_allowed && self.wants_videos.get() {
            SearchKind::MusicVideos
        } else {
            SearchKind::Songs
        }
    }

    /// Searches online for what is in the search box.
    pub fn search_again(self) {
        #[derive(Serialize)]
        struct Search {
            text: String,
            kind: SearchKind,
        }
        let kind = untrack(|| self.search_kind());
        let text = self.search.with_untracked(|text| text.trim().to_owned());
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

    /// Call this when a search was useful.
    pub fn remember_search(self) {
        let text = self.search.with_untracked(|text| text.trim().to_owned());
        if text.is_empty() {
            return;
        }
        self.past_searches.update(|past| {
            past.retain(|other| other.to_lowercase() != text.to_lowercase());
            past.insert(0, text);
            past.truncate(MAX_SEARCHES);
        });
        bridge::remember("searches", &self.past_searches.get_untracked());
    }

    pub fn forget_searches(self) {
        self.past_searches.set(Vec::new());
        bridge::remember("searches", &Vec::<String>::new());
    }

    /// Shows what there is of an artist, or anything else that can be searched for.
    pub fn search_for(self, text: String) {
        self.search.set(text);
        self.sheet.set(None);
        self.player_open.set(false);
        self.show_tab(Tab::Search);
    }

    pub fn load_mix(self, id: &str, into: RwSignal<Loading<Songs>>) {
        #[derive(Serialize)]
        struct Open {
            id: String,
        }
        Self::fetch("online_mix", Open { id: id.to_owned() }, into);
    }

    pub fn load_stations(self, choice: StationChoice, into: RwSignal<Loading<Songs>>) {
        #[derive(Serialize)]
        struct Find {
            choice: StationChoice,
        }
        Self::fetch("radio_stations", Find { choice }, into);
    }

    /// Saves the playlist that a link leads to, or brings it up to date. Then shows it.
    pub fn save_online_playlist(self, link: String) {
        #[derive(Serialize)]
        struct Save {
            link: String,
        }
        let id = playlist_id(&link);
        self.is_saving.set(true);
        spawn_local(async move {
            let lists = bridge::call("save_online_playlist", &Save { link }).await;
            self.is_saving.set(false);
            self.progress.set(None);
            let lists: Vec<Playlist> = match lists {
                Ok(lists) => lists,
                Err(text) => return self.tell(&text, true),
            };
            let saved = lists
                .iter()
                .find(|list| id.is_some() && list.online_id == id);
            let page = saved.map(|list| Page::Playlist(list.id));
            self.playlists.set(lists);
            let is_asking = self
                .sheet
                .with_untracked(|sheet| *sheet == Some(Sheet::FromYoutube));
            match page {
                // Only if the user still waits for it.
                Some(page) if is_asking => self.open(page),
                _ => self.tell("The playlist is up to date", false),
            }
        });
    }

    // --- The user's account ---

    /// Lets the user log in with Google. `client` is needed the first time on a computer.
    pub fn log_in(self, client: Option<GoogleClient>) {
        #[derive(Serialize)]
        struct LogIn {
            client: Option<GoogleClient>,
        }
        self.is_logging_in.set(true);
        spawn_local(async move {
            let login = bridge::call::<Login>("log_in", &LogIn { client }).await;
            self.is_logging_in.set(false);
            match login {
                Ok(login) => {
                    self.login.set(login);
                    self.typed_client.0.update(String::clear);
                    self.typed_client.1.update(String::clear);
                    self.tell("You are logged in", false);
                }
                Err(text) => {
                    self.tell(&text, true);
                    self.refresh_login();
                }
            }
        });
    }

    pub fn stop_login(self) {
        self.request("stop_login", NoArguments {}, |()| {});
    }

    pub fn log_out(self) {
        spawn_local(async move {
            let login = bridge::call::<Login>("log_out", &NoArguments {}).await;
            let is_account = |page: &OpenPage| matches!(page.page, Page::AccountPlaylist(_));
            self.leave(is_account);
            match login {
                Ok(login) => self.login.set(login),
                Err(text) => {
                    self.tell(&text, true);
                    self.refresh_login();
                }
            }
        });
    }

    fn refresh_login(self) {
        self.request("refresh_account", NoArguments {}, move |login| {
            self.login.set(login);
        });
    }

    /// The songs in one of the user's playlists on YouTube. `again` asks for them even if they
    /// are known.
    pub fn load_account_playlist(
        self,
        id: &str,
        again: bool,
        into: RwSignal<Loading<OnlineSongs>>,
    ) {
        #[derive(Serialize)]
        struct Open {
            id: String,
            again: bool,
        }
        let id = id.to_owned();
        into.set(Loading::Waiting);
        spawn_local(async move {
            let songs = bridge::call("account_playlist", &Open { id, again }).await;
            self.progress.set(None);
            if songs.is_err() {
                // The login may be over.
                self.refresh_login();
            }
            let _ = into.try_set(songs.map_or_else(Loading::Failed, Loading::Done));
        });
    }

    pub fn load_genre(self, genre: Genre, into: RwSignal<Loading<Vec<Shelf>>>) {
        #[derive(Serialize)]
        struct Open {
            genre: Genre,
        }
        Self::fetch("online_genre", Open { genre }, into);
    }

    // --- Pages ---

    /// Goes to a tab, as it was left. If it is open already, back to its main page.
    pub fn show_tab(self, tab: Tab) {
        self.player_open.set(false);
        self.sheet.set(None);
        if self.tab.get_untracked() != tab {
            self.tab.set(tab);
        } else {
            self.leave(|page| page.tab == tab);
        }
    }

    /// Opens a page that has a way back. A double tap opens it once.
    pub fn open(self, page: Page) {
        self.sheet.set(None);
        self.player_open.set(false);
        let tab = self.tab.get_untracked();
        if self.top_page().is_some_and(|top| top.page == page) {
            return;
        }
        let id = self.next_page.get_value();
        self.next_page.set_value(id + 1);
        self.pages.update(|pages| {
            pages.push(OpenPage {
                id,
                tab,
                page,
                is_leaving: false,
            });
        });
    }

    fn top_page(self) -> Option<OpenPage> {
        let tab = self.tab.get_untracked();
        self.pages.with_untracked(|pages| {
            let mut pages = pages.iter().rev();
            pages
                .find(|page| page.tab == tab && !page.is_leaving)
                .cloned()
        })
    }

    pub fn go_back(self) {
        if let Some(top) = self.top_page() {
            self.leave(move |page| page.id == top.id);
        }
    }

    fn leave(self, which: impl Fn(&OpenPage) -> bool) {
        let mut ids = Vec::new();
        self.pages.maybe_update(|pages| {
            for page in pages.iter_mut().filter(|page| which(page)) {
                page.is_leaving = true;
                ids.push(page.id);
            }
            !ids.is_empty()
        });
        if !ids.is_empty() {
            let remove = move || {
                self.pages
                    .update(|pages| pages.retain(|p| !ids.contains(&p.id)))
            };
            set_timeout(remove, LEAVE_TIME);
        }
    }

    /// What people expect from a phone's Back button: it closes what is in front, then goes
    /// from page to page, out of a search, to Home and then out of the app.
    fn go_back_or_leave(self) {
        if self.sheet.with_untracked(Option::is_some) {
            self.sheet.set(None);
        } else if self.player_open.get_untracked() {
            self.player_open.set(false);
        } else if self.top_page().is_some() {
            self.go_back();
        } else if self.tab.get_untracked() == Tab::Search
            && self.search.with_untracked(|text| !text.is_empty())
        {
            self.search.set(String::new());
        } else if self.tab.get_untracked() != Tab::Home {
            self.show_tab(Tab::Home);
        } else {
            self.request("leave", NoArguments {}, |()| {});
        }
    }

    pub fn tell(self, text: &str, is_error: bool) {
        let text = text.to_owned();
        self.show(Notice { text, is_error });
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
