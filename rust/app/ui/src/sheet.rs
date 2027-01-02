//! Sheets that come up from the bottom: what can be done with a song, what plays next, and
//! short questions.
//!
//! They stop below the cover, because nothing may be in front of YouTube's player.

use std::time::Duration;

use leptos::prelude::*;
use zofio_core::Track;
use zofio_core::ipc::{GoogleClient, OutsidePage, PlayerCommand, QueueEntry};

use crate::app::{App, Page, use_app};
use crate::icon::{Glyph, Icon, IconButton};
use crate::parts::{Picture, SongRow, VirtualList, artist_name, count, icon_of};
use crate::swipe::{Swipe, Way};

/// How long a sheet takes to leave. Also in `style.css`.
const LEAVE_TIME: Duration = Duration::from_millis(280);
const SLEEP_MINUTES: [u32; 6] = [10, 20, 30, 45, 60, 90];

#[derive(Debug, Clone, PartialEq)]
pub enum Sheet {
    Queue,
    Song {
        song: Track,
        spot: Spot,
    },
    /// Chooses a playlist for these songs.
    AddTo(Vec<Track>),
    /// Asks for the name of a new playlist with these songs.
    NewPlaylist(Vec<Track>),
    /// Asks for the link to a playlist on YouTube.
    FromYoutube,
    /// Asks for what Google calls this app.
    GoogleClient,
    Rename(i64, String),
    Delete(i64, String),
    Sleep,
}

/// Where a song was when its menu was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    List,
    /// The playlist, and the song's position in it.
    Playlist(i64, usize),
    /// The song's index in the queue.
    Queue(usize),
    Player,
}

#[component]
pub fn SheetView() -> impl IntoView {
    let app = use_app();
    // What is shown stays while it leaves.
    let shown = RwSignal::new(None::<Sheet>);
    let is_open = Memo::new(move |_| app.sheet.with(Option::is_some));
    Effect::new(move || match app.sheet.get() {
        Some(sheet) => shown.set(Some(sheet)),
        None => set_timeout(
            move || {
                if !is_open.get_untracked() {
                    shown.set(None);
                }
            },
            LEAVE_TIME,
        ),
    });
    let close = move || app.sheet.set(None);
    let swipe = Swipe::new();
    let pulled = move || swipe.by.get().1.max(0.0);
    view! {
        <div
            class="shade"
            class:open=is_open
            class:over-player=app.player_open
            on:click=move |_| close()
        ></div>
        <section
            class="sheet"
            class:open=is_open
            class:over-player=app.player_open
            class:pulled=move || { pulled() > 0.0 }
            class:tall=move || shown.with(|sheet| *sheet == Some(Sheet::Queue))
            style:transform=move || {
                let pulled = pulled();
                (pulled > 0.0).then(|| format!("translateY({pulled}px)"))
            }
            inert=move || !is_open.get()
        >
            <div
                class="grip"
                on:pointerdown=move |event| swipe.begin(&event)
                on:pointermove=move |event| swipe.follow(&event)
                on:pointerup=move |event| {
                    if swipe.end(&event) == Some(Way::Down) {
                        close();
                    }
                }
                on:pointercancel=move |_| swipe.cancel()
            >
                <i></i>
            </div>
            {move || {
                shown
                    .get()
                    .map(|sheet| match sheet {
                        Sheet::Queue => view! { <Queue /> }.into_any(),
                        Sheet::Song { song, spot } => view! { <SongMenu song spot /> }.into_any(),
                        Sheet::AddTo(songs) => view! { <AddTo songs /> }.into_any(),
                        Sheet::NewPlaylist(songs) => {
                            let on_name = move |name| app.add_playlist(name, songs.clone());
                            view! {
                                <AskName title="New playlist" name=String::new() action="Create" on_name />
                            }
                                .into_any()
                        }
                        Sheet::FromYoutube => view! { <FromYoutube /> }.into_any(),
                        Sheet::GoogleClient => view! { <AskClient /> }.into_any(),
                        Sheet::Rename(id, name) => {
                            let on_name = move |name| {
                                app.change_playlist(id, |playlist| playlist.name = name);
                            };
                            view! { <AskName title="Rename playlist" name action="Rename" on_name /> }
                                .into_any()
                        }
                        Sheet::Delete(id, name) => view! { <Delete id name /> }.into_any(),
                        Sheet::Sleep => view! { <Sleep /> }.into_any(),
                    })
            }}
        </section>
    }
}

/// One thing that can be done.
#[component]
fn Action(
    icon: Icon,
    #[prop(into)] text: String,
    on_press: impl Fn() + 'static,
    #[prop(optional)] stays: bool,
) -> impl IntoView {
    let app = use_app();
    view! {
        <button
            class="action"
            on:click=move |_| {
                if !stays {
                    app.sheet.set(None);
                }
                on_press();
            }
        >
            <Glyph icon />
            <span>{text}</span>
        </button>
    }
}

#[component]
fn SongMenu(song: Track, spot: Spot) -> impl IntoView {
    let app = use_app();
    let is_online = song.is_online();
    let is_station = song.is_station();
    let is_favorite = app.is_favorite(&song.key());
    let is_current = app.current.get_untracked() == Some(song.key());
    let give = move |song: &Track, act: fn(App, Track)| {
        let song = song.clone();
        move || act(app, song.clone())
    };
    let next = give(&song, |app, song| app.enqueue(vec![song], true));
    let last = give(&song, |app, song| app.enqueue(vec![song], false));
    let similar = give(&song, |app, song| {
        app.play(&[song], 0);
        app.tell("Similar songs follow", false);
    });
    let favorite = give(&song, App::toggle_favorite);
    let add = give(&song, |app, song| {
        app.sheet.set(Some(Sheet::AddTo(vec![song])));
    });
    let artist = song.artist.clone();
    let device_artist = song.artist.clone();
    view! {
        <div class="sheet-song">
            <Picture artwork=song.artwork.clone() fallback=icon_of(&song) />
            <span class="song-text">
                <span class="song-title" dir="auto">{song.title.clone()}</span>
                <span class="song-artist" dir="auto">{artist_name(&song)}</span>
            </span>
        </div>
        <div class="actions-list">
            {(spot != Spot::Player && !is_station)
                .then(|| {
                    view! {
                        <Action icon=Icon::PlayNext text="Play next" on_press=next />
                        <Action icon=Icon::Queue text="Add to the queue" on_press=last />
                    }
                })}
            <Action
                icon=if is_favorite { Icon::Heart } else { Icon::HeartOutline }
                text=if is_favorite { "Remove from favorites" } else { "Add to favorites" }
                on_press=favorite
            />
            {(!is_station)
                .then(|| {
                    view! {
                        <Action
                            icon=Icon::PutInList
                            text="Add to a playlist"
                            on_press=add
                            stays=true
                        />
                    }
                })}
            {(is_online && !(is_current && spot == Spot::Player))
                .then(|| {
                    view! {
                        <Action icon=Icon::Radio text="Play this and similar songs" on_press=similar />
                    }
                })}
            {artist
                .filter(|_| is_online)
                .map(|artist| {
                    // The first of several artists finds more.
                    let first = artist.split([',', '&']).next().unwrap_or(&artist).trim();
                    let name = first.to_owned();
                    view! {
                        <Action
                            icon=Icon::Person
                            text=format!("More from {first}")
                            on_press=move || app.search_for(name.clone())
                        />
                    }
                })}
            {(!is_online && !is_station)
                .then(|| {
                    view! {
                        <Action
                            icon=Icon::Person
                            text="Go to the artist"
                            on_press=move || app.open(Page::Artist(device_artist.clone()))
                        />
                    }
                })}
            {match spot {
                Spot::Playlist(id, index) => {
                    let remove = move || {
                        app.change_playlist(
                            id,
                            |playlist| {
                                if index < playlist.tracks.len() {
                                    playlist.tracks.remove(index);
                                }
                            },
                        );
                    };
                    view! {
                        <Action icon=Icon::Delete text="Remove from this playlist" on_press=remove />
                    }
                        .into_any()
                }
                Spot::Queue(index) if !is_current => {
                    let remove = move || app.control(PlayerCommand::Remove(index));
                    view! { <Action icon=Icon::Close text="Take out of the queue" on_press=remove /> }
                        .into_any()
                }
                Spot::Player => {
                    view! {
                        <Action
                            icon=Icon::Moon
                            text="Sleep timer"
                            on_press=move || app.sheet.set(Some(Sheet::Sleep))
                            stays=true
                        />
                        // YouTube's player has a menu of its own for the speed.
                        {(!is_online && !is_station)
                            .then(|| {
                                view! {
                                    <Action
                                        icon=Icon::Effects
                                        text="Speed and pitch"
                                        on_press=move || app.open(Page::Effects)
                                    />
                                }
                            })}
                    }
                        .into_any()
                }
                _ => ().into_any(),
            }}
        </div>
    }
}

#[component]
fn AddTo(songs: Vec<Track>) -> impl IntoView {
    let app = use_app();
    let rows = {
        let songs = songs.clone();
        move || {
            let playlists = app.playlists.get().into_iter().rev();
            playlists
                .filter(|playlist| playlist.online_id.is_none())
                .map(|playlist| {
                    let songs = songs.clone();
                    let add = move || {
                        let songs = songs.clone();
                        app.change_playlist(playlist.id, |playlist| {
                            for song in songs {
                                if !playlist.tracks.contains(&song) {
                                    playlist.tracks.push(song);
                                }
                            }
                        });
                        app.tell("Added to the playlist", false);
                    };
                    view! { <Action icon=Icon::Library text=playlist.name on_press=add /> }
                })
                .collect_view()
        }
    };
    let create = move || app.sheet.set(Some(Sheet::NewPlaylist(songs.clone())));
    view! {
        <h2>"Add to a playlist"</h2>
        <div class="actions-list">
            <Action icon=Icon::Add text="New playlist" on_press=create stays=true />
            {rows}
        </div>
    }
}

#[component]
fn AskName(
    title: &'static str,
    name: String,
    action: &'static str,
    on_name: impl Fn(String) + Send + Sync + 'static,
) -> impl IntoView {
    let app = use_app();
    let name = RwSignal::new(name);
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move || {
        if let Some(input) = input.get() {
            let _ = input.focus();
            input.select();
        }
    });
    let is_empty = move || name.with(|name| name.trim().is_empty());
    view! {
        <h2>{title}</h2>
        <form
            class="ask"
            on:submit=move |event| {
                event.prevent_default();
                if !is_empty() {
                    app.sheet.set(None);
                    on_name(name.with_untracked(|name| name.trim().to_owned()));
                }
            }
        >
            <input
                type="text"
                node_ref=input
                aria-label="Name"
                placeholder="Name"
                maxlength="80"
                autocomplete="off"
                bind:value=name
            />
            <button class="button" type="submit" disabled=is_empty>
                {action}
            </button>
        </form>
    }
}

/// Saves a playlist from YouTube. No login is needed for it.
#[component]
fn FromYoutube() -> impl IntoView {
    let app = use_app();
    let link = RwSignal::new(String::new());
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move || {
        if let Some(input) = input.get() {
            let _ = input.focus();
        }
    });
    let is_empty = move || link.with(|link| link.trim().is_empty());
    view! {
        <h2>"A playlist from YouTube"</h2>
        <p class="sheet-note">
            "In YouTube or YouTube Music, open a playlist, press Share and copy the link. "
            "It works with every playlist that is public or unlisted."
        </p>
        <form
            class="ask"
            on:submit=move |event| {
                event.prevent_default();
                if !is_empty() && !app.is_saving.get_untracked() {
                    app.save_online_playlist(link.get_untracked());
                }
            }
        >
            <input
                type="text"
                inputmode="url"
                node_ref=input
                aria-label="Link"
                placeholder="Paste the link here"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                bind:value=link
            />
            <button
                class="button"
                type="submit"
                disabled=move || is_empty() || app.is_saving.get()
            >
                {move || if app.is_saving.get() { "Saving…" } else { "Save" }}
            </button>
        </form>
    }
}

/// Asks for what every user gets from Google for their own copy of the app.
#[component]
fn AskClient() -> impl IntoView {
    let app = use_app();
    let (id, secret) = app.typed_client;
    let is_ready = move || {
        let has_text = |text: RwSignal<String>| text.with(|text| !text.trim().is_empty());
        has_text(id) && has_text(secret)
    };
    view! {
        <h2>"Connect ZOFIO with Google"</h2>
        <p class="sheet-note">
            "Needed once. On Google's website, make a project for personal use, choose "
            "\"Desktop app\", and copy the two texts that it shows. They stay on this computer."
        </p>
        <form
            class="ask tall"
            on:submit=move |event| {
                event.prevent_default();
                if is_ready() {
                    app.sheet.set(None);
                    let (id, secret) = (id.get_untracked(), secret.get_untracked());
                    app.log_in(Some(GoogleClient { id, secret }));
                }
            }
        >
            <input
                type="text"
                aria-label="Client ID"
                placeholder="Client ID"
                autocomplete="off"
                spellcheck="false"
                bind:value=id
            />
            <input
                type="password"
                aria-label="Client secret"
                placeholder="Client secret"
                autocomplete="off"
                bind:value=secret
            />
            <span class="ask-buttons">
                <button
                    class="button quiet"
                    type="button"
                    on:click=move |_| app.open_outside(OutsidePage::GoogleProject)
                >
                    "Open Google's website"
                </button>
                <button class="button" type="submit" disabled=move || !is_ready()>
                    "Log in"
                </button>
            </span>
        </form>
    }
}

#[component]
fn Delete(id: i64, name: String) -> impl IntoView {
    let app = use_app();
    view! {
        <h2 dir="auto">"Delete " {name} "?"</h2>
        <p class="sheet-note">"The songs themselves stay where they are."</p>
        <div class="actions-list">
            <Action
                icon=Icon::Delete
                text="Delete the playlist"
                on_press=move || {
                    app.go_back();
                    app.delete_playlist(id);
                }
            />
            <Action icon=Icon::Close text="Keep it" on_press=|| () />
        </div>
    }
}

#[component]
fn Sleep() -> impl IntoView {
    let app = use_app();
    let left = move || {
        let left = app.sleep_at.get()? - js_sys::Date::now();
        let minutes = (left / 60_000.0).ceil().max(1.0) as usize;
        Some(format!("Pauses in {}", count(minutes, "minute")))
    };
    view! {
        <h2>"Pause the music after"</h2>
        {move || left().map(|text| view! { <p class="sheet-note">{text}</p> })}
        <div class="minutes">
            {SLEEP_MINUTES
                .map(|minutes| {
                    view! {
                        <button on:click=move |_| {
                            app.sheet.set(None);
                            app.sleep_after(Some(minutes));
                        }>
                            <b>{minutes}</b>
                            "minutes"
                        </button>
                    }
                })
                .collect_view()}
        </div>
        <Show when=move || app.sleep_at.get().is_some()>
            <div class="actions-list">
                <Action
                    icon=Icon::Close
                    text="Do not pause"
                    on_press=move || app.sleep_after(None)
                />
            </div>
        </Show>
    }
}

/// What plays next, and what has played.
#[component]
pub fn Queue() -> impl IntoView {
    let app = use_app();
    let place = Memo::new(move |_| app.player.with(|now| now.place));
    let row = move |index: usize, entry: QueueEntry| {
        let on_choose = move || app.control(PlayerCommand::JumpTo(entry.index));
        let spot = Spot::Queue(entry.index);
        let is_current = move || place.get() == index;
        view! { <SongRow song=entry.track spot is_current on_choose /> }.into_any()
    };
    let save = move || {
        let songs = app.queue.with_untracked(|queue| {
            let songs = queue.iter().map(|entry| entry.track.clone());
            songs.collect()
        });
        app.sheet.set(Some(Sheet::NewPlaylist(songs)));
    };
    view! {
        <div class="queue" aria-label="Up next">
            <header>
                <h2>{move || if app.is_radio.get() { "Stations" } else { "Up next" }}</h2>
                <Show when=move || !app.is_radio.get()>
                    <IconButton icon=Icon::PutInList label="Save as a playlist" on_press=save />
                </Show>
            </header>
            <VirtualList
                items=app.queue
                key=|entry: &QueueEntry| format!("{} {}", entry.index, entry.track.key())
                row
                first=place.get_untracked()
            />
        </div>
    }
}
