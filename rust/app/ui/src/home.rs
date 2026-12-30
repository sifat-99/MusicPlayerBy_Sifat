//! Home: YouTube Music, and a few songs from the device.

use std::sync::Arc;

use leptos::prelude::*;
use zofio_core::youtube::{Playlist, SearchKind, Shelf};
use zofio_core::{Track, library};

use crate::app::{Loading, Page, Songs, random_seed, use_app};
use crate::icon::{Glyph, Icon, IconButton};
use crate::pages::{Card, copy, select};
use crate::parts::{Empty, Header, SearchBox, SongList, artist_name, count};

const PICKS: usize = 12;

#[component]
pub fn HomePage() -> impl IntoView {
    let app = use_app();
    let query = app.home_search;
    let is_searching = Memo::new(move |_| query.with(|query| !query.trim().is_empty()));
    view! {
        <Header title="Home">
            <IconButton
                class="phone-only"
                icon=Icon::Heart
                label="Favorites"
                on_press=move || app.open(Page::Favorites)
            />
            <IconButton
                class="phone-only"
                icon=Icon::Settings
                label="Settings"
                on_press=move || app.open(Page::Settings)
            />
        </Header>
        <SearchBox query label="Search YouTube Music" />
        <Show when=move || is_searching.get() fallback=Discover>
            <Results />
        </Show>
    }
}

/// What is not there yet, or why it will not come.
#[component]
fn Missing(problem: Option<String>, on_retry: impl Fn() + 'static) -> impl IntoView {
    match problem {
        None => view! { <p class="loading">"Loading…"</p> }.into_any(),
        Some(text) => view! {
            <div class="missing">
                <p>{text}</p>
                <button class="button" on:click=move |_| on_retry()>
                    <Glyph icon=Icon::Refresh />
                    "Try again"
                </button>
            </div>
        }
        .into_any(),
    }
}

#[component]
fn Results() -> impl IntoView {
    let app = use_app();
    let kind = app.search_kind;
    let tab = move |name: &'static str, own: SearchKind| {
        view! {
            <button
                role="tab"
                aria-selected=move || (kind.get() == own).to_string()
                on:click=move |_| kind.set(own)
            >
                {name}
            </button>
        }
    };
    let songs = Memo::new(move |_| match app.results.get() {
        Loading::Done(songs) => songs,
        _ => Songs::default(),
    });
    // Without the songs, so that new ones only change the list.
    let state = Memo::new(move |_| {
        app.results.with(|results| match results {
            Loading::Waiting => Loading::Waiting,
            Loading::Failed(text) => Loading::Failed(text.clone()),
            Loading::Done(songs) => Loading::Done(!songs.is_empty()),
        })
    });
    view! {
        <div class="switch" role="tablist">
            {tab("Songs", SearchKind::Songs)}
            {tab("Videos", SearchKind::Videos)}
        </div>
        {move || match state.get() {
            Loading::Done(true) => {
                view! { <SongList songs query=app.home_search alone=true /> }.into_any()
            }
            Loading::Done(false) => {
                view! { <Empty icon=Icon::Search text="Nothing found" /> }.into_any()
            }
            Loading::Waiting => {
                view! { <Missing problem=None on_retry=|| () /> }.into_any()
            }
            Loading::Failed(text) => {
                view! { <Missing problem=Some(text) on_retry=move || app.search_again() /> }
                    .into_any()
            }
        }}
    }
}

#[component]
fn Discover() -> impl IntoView {
    let app = use_app();
    view! {
        <div class="scroll">
            {move || {
                app.picks
                    .with(|picks| !picks.is_empty())
                    .then(|| {
                        view! {
                            <div class="section-title">
                                <h2>"Quick picks"</h2>
                                <IconButton
                                    icon=Icon::Refresh
                                    label="Other picks"
                                    on_press=move || app.pick_again()
                                />
                            </div>
                            <SongCards songs=app.picks.get() most=PICKS />
                        }
                    })
            }}
            {move || match app.home.get() {
                Loading::Waiting => view! { <Missing problem=None on_retry=|| () /> }.into_any(),
                Loading::Failed(text) => {
                    view! { <Missing problem=Some(text) on_retry=move || app.load_home() /> }
                        .into_any()
                }
                Loading::Done(home) => {
                    let hits = Arc::new(home.hits);
                    view! {
                        {(!hits.is_empty())
                            .then(|| {
                                view! {
                                    <h2 class="section-title">"Today's biggest hits"</h2>
                                    <SongCards songs=hits />
                                }
                            })}
                        {home
                            .shelves
                            .into_iter()
                            .map(|shelf| view! { <Playlists shelf /> })
                            .collect_view()}
                    }
                        .into_any()
                }
            }}
            <OnThisDevice />
        </div>
    }
}

/// Songs next to each other. Playing one queues them all.
#[component]
fn SongCards(songs: Songs, #[prop(default = usize::MAX)] most: usize) -> impl IntoView {
    let app = use_app();
    let cards = songs
        .iter()
        .take(most)
        .enumerate()
        .map(|(index, song)| {
            let songs = Arc::clone(&songs);
            view! {
                <Card
                    title=song.title.clone()
                    detail=artist_name(song)
                    artwork=song.artwork.clone()
                    icon=Icon::Note
                    on_press=move || app.choose(&songs, index)
                />
            }
        })
        .collect_view();
    view! { <div class="shelf">{cards}</div> }
}

#[component]
fn Playlists(shelf: Shelf) -> impl IntoView {
    let app = use_app();
    let cards = shelf
        .playlists
        .into_iter()
        .map(|playlist| {
            view! {
                <Card
                    title=playlist.title.clone()
                    detail=playlist.detail.clone().unwrap_or_default()
                    artwork=playlist.artwork.clone()
                    icon=Icon::Library
                    on_press=move || app.open(Page::Playlist(playlist.clone()))
                />
            }
        })
        .collect_view();
    view! {
        <h2 class="section-title">{shelf.title}</h2>
        <div class="shelf">{cards}</div>
    }
}

#[component]
fn OnThisDevice() -> impl IntoView {
    let app = use_app();
    let seed = app.quick_picks_seed;
    let picks = Memo::new(move |_| {
        app.songs.with(|songs| {
            select(songs, |songs: &[&Track]| {
                copy(library::quick_picks(songs, PICKS, seed.get()))
            })
        })
    });
    let cards = move || {
        picks
            .get()
            .iter()
            .map(|song| {
                let key = song.key();
                view! {
                    <Card
                        title=song.title.clone()
                        detail=artist_name(song)
                        artwork=song.artwork.clone()
                        icon=Icon::Note
                        on_press=move || {
                            // The rest of the library follows, as in the Songs tab.
                            let songs = app.songs.get_untracked();
                            let index = songs.iter().position(|song| song.key() == key);
                            if let Some(index) = index {
                                app.choose(&songs, index);
                            }
                        }
                    />
                }
            })
            .collect_view()
    };
    view! {
        <Show when=move || picks.with(|picks| !picks.is_empty())>
            <div class="section-title">
                <h2>"On this device"</h2>
                <IconButton
                    icon=Icon::Refresh
                    label="Other songs"
                    on_press=move || seed.set(random_seed())
                />
            </div>
            <div class="shelf">{cards}</div>
        </Show>
    }
}

#[component]
pub fn PlaylistPage(playlist: Playlist) -> impl IntoView {
    let app = use_app();
    let songs = RwSignal::new(Loading::<Songs>::Waiting);
    let id = playlist.id;
    let load = move || app.load_playlist(&id, songs);
    load();
    let list = Memo::new(move |_| match songs.get() {
        Loading::Done(songs) => songs,
        _ => Songs::default(),
    });
    view! {
        <Header
            title=playlist.title
            detail=Signal::derive(move || {
                let songs = list.with(|songs| songs.len());
                if songs == 0 { String::new() } else { count(songs, "song") }
            })
        />
        {move || {
            let load = load.clone();
            match songs.get() {
                Loading::Done(_) => view! { <SongList songs=list /> }.into_any(),
                Loading::Waiting => view! { <Missing problem=None on_retry=|| () /> }.into_any(),
                Loading::Failed(text) => {
                    view! { <Missing problem=Some(text) on_retry=load /> }.into_any()
                }
            }
        }}
    }
}
