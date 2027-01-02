//! Home: what is popular, what was played, and mixes from YouTube Music.

use std::sync::Arc;

use leptos::prelude::*;
use zofio_core::youtube::{Genre, OnlinePlaylist, Shelf};
use zofio_core::{Track, library};

use crate::account::{icon_of, length_of};
use crate::app::{Loading, Page, Songs, random_seed, use_app};
use crate::icon::{Glyph, Icon, IconButton};
use crate::pages::{Card, copy, select};
use crate::parts::{self, Missing, Picture, SongRow, artist_name};
use crate::radio::RadioShelf;
use crate::sheet::Spot;

/// How many of the popular songs are in the row.
const SLEEVES: usize = 15;
const PICKS: usize = 16;
const PLAYED: usize = 15;
/// Shown as buttons at the top, if YouTube Music has them. The rest is in Search.
const SHORTCUTS: [&str; 8] = [
    "Bengali",
    "Hindi",
    "Romance",
    "Chill",
    "Folk & acoustic",
    "Sad",
    "Party",
    "Sleep",
];

#[component]
pub fn HomePage() -> impl IntoView {
    let app = use_app();
    let genres = Memo::new(move |_| {
        app.home.with(|home| match home {
            Loading::Done(home) => {
                let find = |title| home.genres.iter().find(|genre| genre.title == title);
                SHORTCUTS.into_iter().filter_map(find).cloned().collect()
            }
            _ => Vec::<Genre>::new(),
        })
    });
    let popular = Memo::new(move |_| {
        app.home.with(|home| match home {
            Loading::Done(home) => Songs::new(home.popular.clone()),
            _ => Songs::default(),
        })
    });
    let shelves = Memo::new(move |_| {
        app.home.with(|home| match home {
            Loading::Done(home) => home.shelves.clone(),
            _ => Vec::new(),
        })
    });
    // Without what was found, so that only the parts that have changed are drawn again.
    let problem = Memo::new(move |_| {
        app.home.with(|home| match home {
            Loading::Waiting => Some(None),
            Loading::Failed(text) => Some(Some(text.clone())),
            Loading::Done(_) => None,
        })
    });
    view! {
        <div class="scroll home">
            <header class="home-top">
                <span class="brand">
                    <Glyph icon=Icon::Waves />
                    "ZOFIO"
                </span>
                <IconButton
                    icon=Icon::Settings
                    label="Settings"
                    on_press=move || app.open(Page::Settings)
                />
            </header>
            <div class="chips">
                <For each=move || genres.get() key=|genre| genre.title.clone() let(genre)>
                    <button class="chip" on:click={
                        let genre = genre.clone();
                        move |_| app.open(Page::Genre(genre.clone()))
                    }>{genre.title.clone()}</button>
                </For>
            </div>
            {move || match problem.get() {
                Some(Some(text)) => {
                    view! { <Missing reason=text on_retry=move || app.load_home() /> }.into_any()
                }
                Some(None) => view! { <Ghosts /> }.into_any(),
                None => ().into_any(),
            }}
            {move || {
                let songs = app.for_you.get();
                let on_other = Callback::new(move |()| app.choose_for_you(true));
                (!songs.is_empty()).then(|| view! { <Crate title="For you" songs on_other /> })
            }}
            {move || {
                let songs = popular.get();
                (!songs.is_empty()).then(|| view! { <Crate title="Popular now" songs /> })
            }}
            <AccountPlaylists />
            <QuickPicks />
            <Played />
            <RadioShelf />
            <For each=move || shelves.get() key=|shelf| shelf.title.clone() let(shelf)>
                <Mixes shelf />
            </For>
            <OnThisDevice />
        </div>
    }
}

/// Takes the place of what is on its way.
#[component]
fn Ghosts() -> impl IntoView {
    view! {
        <div class="ghosts" aria-label="Loading">
            <div class="ghost-title"></div>
            <div class="ghost-sleeves">
                <div></div>
                <div></div>
                <div></div>
            </div>
            <div class="ghost-title"></div>
            <div class="ghost-row"></div>
            <div class="ghost-row"></div>
            <div class="ghost-row"></div>
        </div>
    }
}

/// Large covers that turn like records in a crate.
#[component]
fn Crate(
    title: &'static str,
    songs: Songs,
    /// Puts other songs in their place.
    #[prop(optional, into)]
    on_other: Option<Callback<()>>,
) -> impl IntoView {
    let app = use_app();
    let all = Arc::clone(&songs);
    let sleeves = songs
        .iter()
        .take(SLEEVES)
        .enumerate()
        .map(|(index, song)| {
            let songs = Arc::clone(&songs);
            view! {
                <button class="sleeve" on:click=move |_| app.choose(&songs, index)>
                    <Picture artwork=song.artwork.clone() size=480 />
                    <span class="song-title" dir="auto">{song.title.clone()}</span>
                    <span class="song-artist" dir="auto">{artist_name(song)}</span>
                </button>
            }
        })
        .collect_view();
    view! {
        <div class="section">
            <h2>{title}</h2>
            <span class="section-buttons">
                <button class="chip" on:click=move |_| app.play_all(&all, false)>
                    <Glyph icon=Icon::Play />
                    "Play all"
                </button>
                {on_other
                    .map(|on_other| {
                        view! {
                            <IconButton
                                icon=Icon::Refresh
                                label="Other songs"
                                on_press=move || on_other.run(())
                            />
                        }
                    })}
            </span>
        </div>
        <div class="crate">{sleeves}</div>
    }
}

/// Songs like ones that the user knows, in columns.
#[component]
fn QuickPicks() -> impl IntoView {
    let app = use_app();
    let rows = move || {
        let songs = app.picks.get();
        let row = |(index, song): (usize, &Track)| {
            let key = song.key();
            let songs = Arc::clone(&songs);
            let is_current = move || app.current.get() == Some(key.clone());
            let on_choose = move || app.choose(&songs, index);
            view! { <SongRow song=song.clone() spot=Spot::List is_current on_choose /> }
        };
        songs.iter().take(PICKS).enumerate().map(row).collect_view()
    };
    view! {
        <Show when=move || app.picks.with(|picks| !picks.is_empty())>
            <div class="section">
                <h2>"Quick picks"</h2>
                <IconButton
                    icon=Icon::Refresh
                    label="Other songs"
                    on_press=move || app.pick_again()
                />
            </div>
            <div class="columns">{rows}</div>
        </Show>
    }
}

/// The songs played last.
#[component]
fn Played() -> impl IntoView {
    let app = use_app();
    let cards = move || {
        let songs = Songs::new(app.recent.get());
        let card = |(index, song): (usize, &Track)| {
            let songs = Arc::clone(&songs);
            view! {
                <Card
                    title=song.title.clone()
                    detail=artist_name(song)
                    artwork=song.artwork.clone()
                    icon=parts::icon_of(song)
                    on_press=move || app.choose(&songs, index)
                />
            }
        };
        songs
            .iter()
            .take(PLAYED)
            .enumerate()
            .map(card)
            .collect_view()
    };
    view! {
        <Show when=move || app.recent.with(|recent| !recent.is_empty())>
            <div class="section">
                <h2>"Played lately"</h2>
                <IconButton
                    icon=Icon::Open
                    label="Show all"
                    on_press=move || app.open(Page::Recent)
                />
            </div>
            <div class="shelf small">{cards}</div>
        </Show>
    }
}

/// The user's playlists on YouTube, after they have logged in.
#[component]
fn AccountPlaylists() -> impl IntoView {
    let app = use_app();
    let playlists = Memo::new(move |_| {
        app.login.with(|login| {
            let account = login.account.as_ref();
            account.map_or(Vec::new(), |account| account.playlists.clone())
        })
    });
    let cards = move || {
        let card = |list: OnlinePlaylist| {
            view! {
                <Card
                    class="stack"
                    title=list.title.clone()
                    detail=length_of(&list)
                    artwork=list.artwork.clone()
                    icon=icon_of(&list)
                    on_press=move || app.open(Page::AccountPlaylist(list.clone()))
                />
            }
        };
        playlists.get().into_iter().map(card).collect_view()
    };
    view! {
        <Show when=move || playlists.with(|playlists| !playlists.is_empty())>
            <div class="section">
                <h2>"Your playlists on YouTube"</h2>
            </div>
            <div class="shelf">{cards}</div>
        </Show>
    }
}

/// A row of mixes. Each looks like a small stack of records.
#[component]
pub fn Mixes(shelf: Shelf) -> impl IntoView {
    let app = use_app();
    let cards = shelf
        .mixes
        .into_iter()
        .map(|mix| {
            view! {
                <Card
                    class="stack"
                    title=mix.title.clone()
                    detail=mix.detail.clone().unwrap_or_default()
                    artwork=mix.artwork.clone()
                    icon=Icon::Library
                    on_press=move || app.open(Page::Mix(mix.clone()))
                />
            }
        })
        .collect_view();
    view! {
        <div class="section">
            <h2 dir="auto">{shelf.title}</h2>
        </div>
        <div class="shelf">{cards}</div>
    }
}

#[component]
fn OnThisDevice() -> impl IntoView {
    let app = use_app();
    let seed = RwSignal::new(random_seed());
    let picks = Memo::new(move |_| {
        app.songs.with(|songs| {
            select(songs, |songs: &[&Track]| {
                copy(library::quick_picks(songs, PLAYED, seed.get()))
            })
        })
    });
    let cards = move || {
        picks
            .get()
            .iter()
            .map(|song| {
                let key = song.key();
                let on_press = move || {
                    // The rest of the library follows, as on the page with all songs.
                    let songs = app.songs.get_untracked();
                    if let Some(index) = songs.iter().position(|song| song.key() == key) {
                        app.choose(&songs, index);
                    }
                };
                view! {
                    <Card
                        title=song.title.clone()
                        detail=artist_name(song)
                        artwork=song.artwork.clone()
                        icon=Icon::Note
                        on_press
                    />
                }
            })
            .collect_view()
    };
    view! {
        <Show when=move || picks.with(|picks| !picks.is_empty())>
            <div class="section">
                <h2>"On this device"</h2>
                <IconButton
                    icon=Icon::Refresh
                    label="Other songs"
                    on_press=move || seed.set(random_seed())
                />
            </div>
            <div class="shelf small">{cards}</div>
        </Show>
    }
}
