//! Home, Songs, Library, Folders and Favorites, and the pages inside them.

use std::sync::Arc;

use leptos::prelude::*;
use zofio_core::{Artwork, Track, TrackKey, folder, library};

use crate::app::{App, Page, Songs, use_app};
use crate::icon::{Glyph, Icon, IconButton};
use crate::parts::{
    Empty, Header, NoSongs, Picture, SearchBox, SongList, UNKNOWN_ARTIST, artist_name, count,
};

const QUICK_PICKS: usize = 10;

/// Applies a function from [`library`] to some songs, and copies the result.
fn select(songs: &Songs, pick: impl FnOnce(&[&Track]) -> Vec<Track>) -> Songs {
    Arc::new(pick(&songs.iter().collect::<Vec<_>>()))
}

fn found(songs: &Songs, query: &str) -> Songs {
    if query.trim().is_empty() {
        return Arc::clone(songs);
    }
    select(songs, |songs| copy(library::search(songs, query)))
}

fn copy(tracks: Vec<&Track>) -> Vec<Track> {
    tracks.into_iter().cloned().collect()
}

fn first_picture(tracks: &[&Track]) -> Option<Artwork> {
    tracks.iter().find_map(|track| track.artwork.clone())
}

fn has_songs(app: App) -> Memo<bool> {
    Memo::new(move |_| app.songs.with(|songs| !songs.is_empty()))
}

#[component]
pub fn HomePage() -> impl IntoView {
    let app = use_app();
    let query = RwSignal::new(String::new());
    let is_searching = Memo::new(move |_| query.with(|query| !query.trim().is_empty()));
    let results = Memo::new(move |_| app.songs.with(|songs| found(songs, &query.read())));
    let any = has_songs(app);
    view! {
        <Header
            title="Home"
            detail=Signal::derive(move || {
                let songs = app.songs.with(|songs| songs.len());
                if songs == 0 { String::new() } else { count(songs, "song") }
            })
        >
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
        <Show when=move || any.get() fallback=NoSongs>
            <SearchBox query label="Search songs, artists and albums" />
            <Show when=move || is_searching.get() fallback=QuickPicks>
                <Show
                    when=move || results.with(|songs| !songs.is_empty())
                    fallback=|| view! { <Empty icon=Icon::Search text="Nothing found" /> }
                >
                    <SongList songs=results query />
                </Show>
            </Show>
        </Show>
    }
}

#[component]
fn QuickPicks() -> impl IntoView {
    let app = use_app();
    let seed = RwSignal::new(js_sys::Math::random().to_bits());
    let picks = Memo::new(move |_| {
        app.songs.with(|songs| {
            select(songs, |songs| {
                copy(library::quick_picks(songs, QUICK_PICKS, seed.get()))
            })
        })
    });
    view! {
        <div class="scroll">
            <button class="button" on:click=move |_| app.shuffle_all()>
                <Glyph icon=Icon::Shuffle />
                "Shuffle all songs"
            </button>
            <div class="section-title">
                <h2>"Quick picks"</h2>
                <IconButton
                    icon=Icon::Refresh
                    label="Other picks"
                    on_press=move || seed.set(js_sys::Math::random().to_bits())
                />
            </div>
            <div class="grid">
                {move || {
                    picks
                        .get()
                        .iter()
                        .map(|song| {
                            let key = song.key();
                            let artist = artist_name(song);
                            view! {
                                <Card
                                    title=song.title.clone()
                                    detail=artist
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
                }}
            </div>
        </div>
    }
}

/// A picture with two lines of text below it.
#[component]
fn Card(
    title: String,
    detail: String,
    artwork: Option<Artwork>,
    icon: Icon,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    view! {
        <button class="card" on:click=move |_| on_press()>
            <Picture artwork fallback=icon />
            <span class="song-title" dir="auto">{title}</span>
            <span class="song-artist" dir="auto">{detail}</span>
        </button>
    }
}

#[component]
pub fn SongsPage() -> impl IntoView {
    let app = use_app();
    let query = RwSignal::new(String::new());
    let results = Memo::new(move |_| app.songs.with(|songs| found(songs, &query.read())));
    let any = has_songs(app);
    view! {
        <Header
            title="Songs"
            detail=Signal::derive(move || {
                let scanning = app.library.with(|library| library.scanning);
                if scanning { "Looking for songs…".to_owned() } else { String::new() }
            })
        />
        <Show when=move || any.get() fallback=NoSongs>
            <SearchBox query label="Search songs, artists and albums" />
            <Show
                when=move || results.with(|songs| !songs.is_empty())
                fallback=|| view! { <Empty icon=Icon::Search text="Nothing found" /> }
            >
                <SongList songs=results letters=true query />
            </Show>
        </Show>
    }
}

#[component]
pub fn LibraryPage() -> impl IntoView {
    let app = use_app();
    let albums = app.library_shows_albums;
    let any = has_songs(app);
    let tab = move |name: &'static str, shows_albums: bool| {
        view! {
            <button
                role="tab"
                aria-selected=move || (albums.get() == shows_albums).to_string()
                on:click=move |_| albums.set(shows_albums)
            >
                {name}
            </button>
        }
    };
    view! {
        <Header title="Library" />
        <Show when=move || any.get() fallback=NoSongs>
            <div class="switch" role="tablist">
                {tab("Artists", false)}
                {tab("Albums", true)}
            </div>
            <div class="scroll">
                <Show when=move || albums.get() fallback=Artists>
                    <Albums />
                </Show>
            </div>
        </Show>
    }
}

/// A row that opens another page.
#[component]
fn GroupRow(
    title: String,
    detail: String,
    artwork: Option<Artwork>,
    icon: Icon,
    page: Page,
    #[prop(optional)] round: bool,
) -> impl IntoView {
    let app = use_app();
    view! {
        <button class="group" class:round=round on:click=move |_| app.open(page.clone())>
            <Picture artwork fallback=icon />
            <span class="song-text">
                <span class="song-title" dir="auto">{title}</span>
                <span class="song-artist">{detail}</span>
            </span>
            <Glyph icon=Icon::Open />
        </button>
    }
}

#[component]
fn Artists() -> impl IntoView {
    let app = use_app();
    move || {
        app.songs.with(|songs| {
            library::by_artist(&songs.iter().collect::<Vec<_>>())
                .into_iter()
                .map(|(name, tracks)| {
                    let name = name.map(str::to_owned);
                    view! {
                        <GroupRow
                            title=name.clone().unwrap_or(UNKNOWN_ARTIST.to_owned())
                            detail=count(tracks.len(), "song")
                            artwork=first_picture(&tracks)
                            icon=Icon::Person
                            page=Page::Artist(name)
                            round=true
                        />
                    }
                })
                .collect_view()
        })
    }
}

#[component]
fn Albums() -> impl IntoView {
    let app = use_app();
    let has_albums = Memo::new(move |_| {
        app.songs
            .with(|songs| songs.iter().any(|song| song.album.is_some()))
    });
    let cards = move || {
        app.songs.with(|songs| {
            library::by_album(&songs.iter().collect::<Vec<_>>())
                .into_iter()
                .map(|album| {
                    let page = Page::Album(album.tracks[0].key());
                    view! {
                        <Card
                            title=album.title.to_owned()
                            detail=album.artist.unwrap_or("Various artists").to_owned()
                            artwork=first_picture(&album.tracks)
                            icon=Icon::Album
                            on_press=move || app.open(page.clone())
                        />
                    }
                })
                .collect_view()
        })
    };
    view! {
        <Show
            when=move || has_albums.get()
            fallback=|| {
                view! { <Empty icon=Icon::Album text="None of your songs name their album" /> }
            }
        >
            <div class="grid">{cards}</div>
        </Show>
    }
}

#[component]
pub fn FoldersPage() -> impl IntoView {
    let app = use_app();
    let any = has_songs(app);
    let rows = move || {
        app.songs.with(|songs| {
            library::by_folder(&songs.iter().collect::<Vec<_>>())
                .into_iter()
                .map(|(path, tracks)| {
                    view! {
                        <GroupRow
                            title=folder::name(path).to_owned()
                            detail=count(tracks.len(), "song")
                            artwork=None
                            icon=Icon::Folder
                            page=Page::Folder(path.to_owned())
                        />
                    }
                })
                .collect_view()
        })
    };
    view! {
        <Header title="Folders" />
        <Show when=move || any.get() fallback=NoSongs>
            <div class="scroll">{rows}</div>
        </Show>
    }
}

/// A page with nothing but a list of songs.
#[component]
fn SongsOf(title: String, #[prop(into)] songs: Signal<Songs>) -> impl IntoView {
    view! {
        <Header
            title
            detail=Signal::derive(move || count(songs.with(|songs| songs.len()), "song"))
        />
        <Show
            when=move || songs.with(|songs| !songs.is_empty())
            fallback=|| view! { <Empty icon=Icon::Note text="These songs are gone" /> }
        >
            <SongList songs />
        </Show>
    }
}

#[component]
pub fn FolderPage(path: String) -> impl IntoView {
    let app = use_app();
    let title = folder::name(&path).to_owned();
    let songs = Memo::new(move |_| {
        app.songs.with(|songs| {
            select(songs, |songs| {
                let folders = library::by_folder(songs);
                folders
                    .get(path.as_str())
                    .cloned()
                    .map(copy)
                    .unwrap_or_default()
            })
        })
    });
    view! { <SongsOf title songs /> }
}

#[component]
pub fn ArtistPage(name: Option<String>) -> impl IntoView {
    let app = use_app();
    let title = name.clone().unwrap_or(UNKNOWN_ARTIST.to_owned());
    let songs = Memo::new(move |_| {
        app.songs.with(|songs| {
            select(songs, |songs| {
                library::by_artist(songs)
                    .into_iter()
                    .find(|(artist, _)| *artist == name.as_deref())
                    .map(|(_, tracks)| copy(tracks))
                    .unwrap_or_default()
            })
        })
    });
    view! { <SongsOf title songs /> }
}

#[component]
pub fn AlbumPage(track: TrackKey) -> impl IntoView {
    let app = use_app();
    let songs = Memo::new(move |_| {
        app.songs.with(|songs| {
            select(songs, |songs| {
                library::by_album(songs)
                    .into_iter()
                    .find(|album| album.tracks.iter().any(|song| song.key() == track))
                    .map(|album| copy(album.tracks))
                    .unwrap_or_default()
            })
        })
    });
    let title = songs.with_untracked(|songs| songs.first().and_then(|song| song.album.clone()));
    view! { <SongsOf title=title.unwrap_or("Album".to_owned()) songs /> }
}

#[component]
pub fn FavoritesPage() -> impl IntoView {
    let app = use_app();
    let songs = Memo::new(move |_| {
        app.library.with(|library| {
            let find = |key: &TrackKey| library.tracks.iter().find(|track| track.key() == *key);
            app.favorites
                .with(|keys| Arc::new(keys.iter().filter_map(find).cloned().collect::<Vec<_>>()))
        })
    });
    view! {
        <Header
            title="Favorites"
            detail=Signal::derive(move || {
                let songs = songs.with(|songs| songs.len());
                if songs == 0 { String::new() } else { count(songs, "song") }
            })
        />
        <Show
            when=move || songs.with(|songs| !songs.is_empty())
            fallback=|| {
                view! {
                    <Empty
                        icon=Icon::HeartOutline
                        text="No favorites yet. Tap the heart next to a song to add it."
                    />
                }
            }
        >
            <SongList songs />
        </Show>
    }
}
