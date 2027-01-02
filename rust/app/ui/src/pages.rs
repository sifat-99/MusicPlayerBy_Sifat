//! The library, and the pages that are opened from others: lists of songs, artists, albums,
//! folders, genres.

use std::sync::Arc;

use leptos::prelude::*;
use zofio_core::ipc::OnlineSongs;
use zofio_core::youtube::{Genre, Mix, OnlinePlaylist, Shelf};
use zofio_core::{Artwork, Favorites, Track, TrackKey, folder, library};

use crate::account::{AccountRows, icon_of};
use crate::app::{App, Loading, Page, Songs, use_app};
use crate::home::Mixes;
use crate::icon::{Glyph, Icon, IconButton};
use crate::parts::{
    Empty, Missing, NoSongs, Picture, SearchBox, SongList, TopBar, UNKNOWN_ARTIST, WaitingRows,
    count,
};
use crate::sheet::Sheet;

/// The large title has gone after this many pixels.
const TITLE_HEIGHT: f64 = 200.0;

/// Applies a function from [`library`] to some songs, and copies the result.
pub fn select(songs: &Songs, pick: impl FnOnce(&[&Track]) -> Vec<Track>) -> Songs {
    Arc::new(pick(&songs.iter().collect::<Vec<_>>()))
}

pub fn copy(tracks: Vec<&Track>) -> Vec<Track> {
    tracks.into_iter().cloned().collect()
}

fn first_picture(tracks: &[&Track]) -> Option<Artwork> {
    tracks.iter().find_map(|track| track.artwork.clone())
}

fn has_songs(app: App) -> Memo<bool> {
    Memo::new(move |_| app.songs.with(|songs| !songs.is_empty()))
}

/// A picture with two lines of text below it.
#[component]
pub fn Card(
    #[prop(optional)] class: &'static str,
    title: String,
    detail: String,
    artwork: Option<Artwork>,
    icon: Icon,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    view! {
        <button class=format!("card {class}") on:click=move |_| on_press()>
            <Picture artwork fallback=icon size=320 />
            <span class="song-title" dir="auto">{title}</span>
            <span class="song-artist" dir="auto">{detail}</span>
        </button>
    }
}

/// A row that opens a page.
#[component]
pub fn GroupRow(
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

/// Up to four different covers of these songs.
fn covers(songs: &[Track]) -> Vec<Artwork> {
    let mut covers: Vec<Artwork> = Vec::new();
    for artwork in songs.iter().filter_map(|song| song.artwork.as_ref()) {
        if !covers.contains(artwork) {
            covers.push(artwork.clone());
        }
        if covers.len() == 4 {
            break;
        }
    }
    if covers.len() < 4 {
        covers.truncate(1);
    }
    covers
}

#[component]
pub fn LibraryPage() -> impl IntoView {
    let app = use_app();
    let tile = move |icon: Icon, name: &'static str, page: Page, number: Signal<String>| {
        view! {
            <button class="tile" on:click=move |_| app.open(page.clone())>
                <Glyph icon />
                <b>{name}</b>
                <small>{number}</small>
            </button>
        }
    };
    let songs = move |number: usize| match number {
        0 => "Nothing yet".to_owned(),
        number => count(number, "song"),
    };
    let favorites = Signal::derive(move || songs(app.favorites.with(Vec::len)));
    let recent = Signal::derive(move || {
        let any = app.recent.with(|recent| !recent.is_empty());
        if any { "Newest first" } else { "Nothing yet" }.to_owned()
    });
    let number_of = move |what: fn(&[&Track]) -> usize| {
        Memo::new(move |_| {
            app.songs
                .with(|songs| what(&songs.iter().collect::<Vec<_>>()))
        })
    };
    let named = |number: Memo<usize>, thing: &'static str| {
        Signal::derive(move || count(number.get(), thing))
    };
    let artists = number_of(|songs| library::by_artist(songs).len());
    let albums = number_of(|songs| library::by_album(songs).len());
    let folders = number_of(|songs| library::by_folder(songs).len());
    let any = has_songs(app);
    let playlists = move || {
        let playlists = app.playlists.get().into_iter().rev();
        playlists
            .map(|playlist| {
                view! {
                    <GroupRow
                        title=playlist.name
                        detail=songs(playlist.tracks.len())
                        artwork=covers(&playlist.tracks).into_iter().next()
                        icon=Icon::Library
                        page=Page::Playlist(playlist.id)
                    />
                }
            })
            .collect_view()
    };
    view! {
        <div class="scroll">
            <header class="page-top">
                <h1>"Library"</h1>
            </header>
            <div class="tiles">
                {tile(Icon::Heart, "Favorites", Page::Favorites, favorites)}
                {tile(Icon::History, "Played lately", Page::Recent, recent)}
                {tile(
                    Icon::Radio,
                    "Radio",
                    Page::Radio(0),
                    Signal::stored("Live stations".to_owned()),
                )}
            </div>
            <div class="section">
                <h2>"Playlists"</h2>
                <span class="section-buttons">
                    <button
                        class="chip"
                        on:click=move |_| app.sheet.set(Some(Sheet::FromYoutube))
                    >
                        "From YouTube"
                    </button>
                    <button
                        class="chip"
                        on:click=move |_| app.sheet.set(Some(Sheet::NewPlaylist(Vec::new())))
                    >
                        <Glyph icon=Icon::Add />
                        "New"
                    </button>
                </span>
            </div>
            <Show when=move || app.playlists.with(|playlists| playlists.is_empty())>
                <p class="hint">
                    "Collect songs in lists of your own: press the three dots next to a song. "
                    "Or save a playlist from YouTube with its link."
                </p>
            </Show>
            {playlists}
            <AccountRows />
            <div class="section">
                <h2>"On this device"</h2>
            </div>
            <p class="hint">"Your own music files. They play without internet and without ads."</p>
            <Show when=move || any.get() fallback=NoSongs>
                <div class="tiles">
                    {tile(
                        Icon::Note,
                        "Songs",
                        Page::Songs,
                        Signal::derive(move || count(app.songs.with(|songs| songs.len()), "song")),
                    )} {tile(Icon::Person, "Artists", Page::Artists, named(artists, "artist"))}
                    {tile(Icon::Album, "Albums", Page::Albums, named(albums, "album"))}
                    {tile(Icon::Folder, "Folders", Page::Folders, named(folders, "folder"))}
                </div>
            </Show>
        </div>
    }
}

/// A page with songs: a large cover and title, then the list.
#[component]
fn SongsOf(
    #[prop(into)] title: Signal<String>,
    #[prop(into)] songs: Signal<Songs>,
    /// What to say when there are none.
    empty: &'static str,
    #[prop(default = Icon::Note)] icon: Icon,
    /// What is on its way, or why it will not come.
    #[prop(optional, into)]
    problem: Signal<Option<Option<String>>>,
    #[prop(optional, into)] on_retry: Option<Callback<()>>,
    /// The user's own playlist with these songs, if they may change it.
    #[prop(optional_no_strip)]
    playlist: Option<i64>,
    /// Something to know about the songs.
    #[prop(optional, into)]
    note: Signal<Option<String>>,
    /// A cover to show before the songs are there.
    #[prop(optional_no_strip)]
    cover: Option<Artwork>,
    #[prop(optional)] children: Option<ChildrenFn>,
) -> impl IntoView {
    let app = use_app();
    let scrolled = RwSignal::new(0.0);
    let above = {
        let cover = cover.clone();
        move || {
            let cover = cover.clone();
            let pictures = Memo::new(move |_| {
                let own = cover.clone().map(|cover| vec![cover]);
                own.unwrap_or_else(|| songs.with(|songs| covers(songs)))
            });
            view! {
                <div class="list-top">
                    <div class="collage" class:four=move || pictures.with(|all| all.len() == 4)>
                        {move || {
                            let all = pictures.get();
                            if all.is_empty() {
                                view! { <Picture artwork=None fallback=icon /> }.into_any()
                            } else {
                                let size = if all.len() == 1 { 480 } else { 240 };
                                all.into_iter()
                                    .map(|artwork| view! { <Picture artwork=Some(artwork) size /> })
                                    .collect_view()
                                    .into_any()
                            }
                        }}
                    </div>
                    <h1 dir="auto">{title}</h1>
                    <p>{move || count(songs.with(|songs| songs.len()), "song")}</p>
                    {move || note.get().map(|note| view! { <p class="list-note">{note}</p> })}
                    <div class="list-buttons">
                        <button
                            class="button"
                            on:click=move |_| app.play_all(&songs.get_untracked(), false)
                        >
                            <Glyph icon=Icon::Play />
                            "Play"
                        </button>
                        <button
                            class="button quiet"
                            on:click=move |_| app.play_all(&songs.get_untracked(), true)
                        >
                            <Glyph icon=Icon::Shuffle />
                            "Shuffle"
                        </button>
                    </div>
                </div>
            }
        }
    };
    let has_title =
        Memo::new(move |_| scrolled.get() > TITLE_HEIGHT || songs.with(|songs| songs.is_empty()));
    let any = Memo::new(move |_| songs.with(|songs| !songs.is_empty()));
    view! {
        <TopBar title has_title>
            {children.map(|children| children())}
        </TopBar>
        {move || match (any.get(), problem.get()) {
            (true, _) => {
                let above = ViewFn::from(above.clone());
                match playlist {
                    Some(playlist) => {
                        view! { <SongList songs playlist above scrolled /> }.into_any()
                    }
                    None => view! { <SongList songs above scrolled /> }.into_any(),
                }
            }
            (false, Some(None)) => view! { <WaitingRows /> }.into_any(),
            (false, Some(Some(reason))) => {
                let retry = move || {
                    if let Some(on_retry) = on_retry {
                        on_retry.run(());
                    }
                };
                view! { <Missing reason on_retry=retry /> }.into_any()
            }
            (false, None) => view! { <Empty icon text=empty.to_owned() /> }.into_any(),
        }}
    }
}

/// What a page says while something is not there: `Some(None)` is on its way, and
/// `Some(Some(reason))` will not come.
fn problem_of<T: Clone + Send + Sync + 'static>(
    what: RwSignal<Loading<T>>,
) -> Signal<Option<Option<String>>> {
    Signal::derive(move || {
        what.with(|what| match what {
            Loading::Waiting => Some(None),
            Loading::Failed(reason) => Some(Some(reason.clone())),
            Loading::Done(_) => None,
        })
    })
}

#[component]
pub fn MixPage(mix: Mix) -> impl IntoView {
    let app = use_app();
    let songs = RwSignal::new(Loading::<Songs>::Waiting);
    let id = mix.id;
    let load = Callback::new(move |()| app.load_mix(&id, songs));
    load.run(());
    let list = Memo::new(move |_| match songs.get() {
        Loading::Done(songs) => songs,
        _ => Songs::default(),
    });
    let title = mix.title;
    let name = title.clone();
    let keep = move || {
        let songs = list.with_untracked(|songs| songs.to_vec());
        if !songs.is_empty() {
            app.add_playlist(name.clone(), songs);
        }
    };
    view! {
        <SongsOf
            title=Signal::stored(title)
            songs=list
            empty="There are no songs in this mix right now"
            problem=problem_of(songs)
            on_retry=load
            cover=mix.artwork
        >
            <IconButton
                icon=Icon::Refresh
                label="Other songs"
                on_press=move || load.run(())
            />
            <IconButton icon=Icon::PutInList label="Save as a playlist" on_press=keep.clone() />
        </SongsOf>
    }
}

/// One of the user's playlists on YouTube.
#[component]
pub fn AccountPlaylistPage(list: OnlinePlaylist) -> impl IntoView {
    let app = use_app();
    let found = RwSignal::new(Loading::<OnlineSongs>::Waiting);
    let icon = icon_of(&list);
    let id = StoredValue::new(list.id);
    let load = move |again| app.load_account_playlist(&id.get_value(), again, found);
    load(false);
    let songs = Memo::new(move |_| {
        found.with(|found| match found {
            Loading::Done(found) => Songs::new(found.songs.clone()),
            _ => Songs::default(),
        })
    });
    let note = Signal::derive(move || {
        found.with(|found| match found {
            Loading::Done(found) if found.is_unfinished => {
                Some("Some songs are still missing. Try again later.".to_owned())
            }
            Loading::Done(found) if found.left_out > 0 => Some(format!(
                "{} without a song on YouTube Music",
                count(found.left_out, "video")
            )),
            _ => None,
        })
    });
    view! {
        <SongsOf
            title=Signal::stored(list.title)
            songs
            icon
            empty="There is no music in this playlist"
            problem=problem_of(found)
            on_retry=Callback::new(move |()| load(true))
            cover=list.artwork
            note
        >
            <IconButton
                icon=Icon::Refresh
                label="Look for changes"
                on_press=move || load(true)
            />
        </SongsOf>
    }
}

#[component]
pub fn GenrePage(genre: Genre) -> impl IntoView {
    let app = use_app();
    let shelves = RwSignal::new(Loading::<Vec<Shelf>>::Waiting);
    let title = Signal::stored(genre.title.clone());
    let load = move || app.load_genre(genre.clone(), shelves);
    load();
    view! {
        <TopBar title />
        {move || match shelves.get() {
            Loading::Waiting => view! { <WaitingRows /> }.into_any(),
            Loading::Failed(reason) => {
                view! { <Missing reason on_retry=load.clone() /> }.into_any()
            }
            Loading::Done(shelves) => {
                let shelves = shelves.into_iter().map(|shelf| view! { <Mixes shelf /> });
                view! { <div class="scroll">{shelves.collect_view()}</div> }.into_any()
            }
        }}
    }
}

#[component]
pub fn FavoritesPage() -> impl IntoView {
    let app = use_app();
    let songs = Memo::new(move |_| {
        app.library.with(|library| {
            let favorites = Favorites::new(app.favorites.get());
            let mut songs = copy(favorites.available(&library.tracks));
            // The newest first.
            songs.reverse();
            Arc::new(songs)
        })
    });
    view! {
        <SongsOf
            title=Signal::stored("Favorites".to_owned())
            songs
            icon=Icon::HeartOutline
            empty="No favorites yet. Press the heart in the player while you hear a good song."
        />
    }
}

#[component]
pub fn RecentPage() -> impl IntoView {
    let app = use_app();
    let songs = Memo::new(move |_| Songs::new(app.recent.get()));
    view! {
        <SongsOf
            title=Signal::stored("Played lately".to_owned())
            songs
            icon=Icon::History
            empty="Songs that you hear appear here"
        />
    }
}

#[component]
pub fn PlaylistPage(id: i64) -> impl IntoView {
    let app = use_app();
    let playlist = Memo::new(move |_| {
        app.playlists
            .with(|playlists| playlists.iter().find(|list| list.id == id).cloned())
    });
    // The songs of a playlist that follows one on YouTube are changed there.
    let online_id = playlist.with_untracked(|list| list.as_ref()?.online_id.clone());
    let own = online_id.is_none().then_some(id);
    let online_id = StoredValue::new(online_id);
    let title = Memo::new(move |_| {
        playlist.with(|playlist| {
            playlist
                .as_ref()
                .map_or(String::new(), |list| list.name.clone())
        })
    });
    let songs = Memo::new(move |_| {
        playlist.with(|playlist| {
            Arc::new(
                playlist
                    .as_ref()
                    .map_or(Vec::new(), |list| list.tracks.clone()),
            )
        })
    });
    view! {
        <SongsOf
            title
            songs
            icon=Icon::Library
            empty="No songs yet. Press the three dots next to a song, then \"Add to a playlist\"."
            playlist=own
        >
            <Show when=move || online_id.with_value(Option::is_some)>
                <IconButton
                    icon=Icon::Refresh
                    label="Look for changes on YouTube"
                    on_press=move || {
                        if let Some(id) = online_id.get_value()
                            && !app.is_saving.get_untracked()
                        {
                            app.tell("Looking for changes…", false);
                            app.save_online_playlist(id);
                        }
                    }
                />
            </Show>
            <IconButton
                icon=Icon::Edit
                label="Rename"
                on_press=move || app.sheet.set(Some(Sheet::Rename(id, title.get_untracked())))
            />
            <IconButton
                icon=Icon::Delete
                label="Delete"
                on_press=move || app.sheet.set(Some(Sheet::Delete(id, title.get_untracked())))
            />
        </SongsOf>
    }
}

// --- On this device ---

#[component]
pub fn SongsPage() -> impl IntoView {
    let app = use_app();
    let query = RwSignal::new(String::new());
    let results = Memo::new(move |_| {
        app.songs.with(|songs| {
            query.with(|query| {
                if query.trim().is_empty() {
                    Arc::clone(songs)
                } else {
                    select(songs, |songs| copy(library::search(songs, query)))
                }
            })
        })
    });
    view! {
        <TopBar title=Signal::stored("Songs".to_owned())>
            <IconButton
                icon=Icon::Shuffle
                label="Shuffle all songs"
                on_press=move || app.play_all(&app.songs.get_untracked(), true)
            />
        </TopBar>
        <SearchBox query label="Search songs, artists and albums" />
        <Show
            when=move || results.with(|songs| !songs.is_empty())
            fallback=|| view! { <Empty icon=Icon::Search text="Nothing found" /> }
        >
            <SongList songs=results letters=true query />
        </Show>
    }
}

#[component]
pub fn ArtistsPage() -> impl IntoView {
    let app = use_app();
    let rows = move || {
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
    };
    view! {
        <TopBar title=Signal::stored("Artists".to_owned()) />
        <div class="scroll">{rows}</div>
    }
}

#[component]
pub fn AlbumsPage() -> impl IntoView {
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
        <TopBar title=Signal::stored("Albums".to_owned()) />
        <Show
            when=move || has_albums.get()
            fallback=|| {
                view! { <Empty icon=Icon::Album text="None of your songs name their album" /> }
            }
        >
            <div class="scroll">
                <div class="grid">{cards}</div>
            </div>
        </Show>
    }
}

#[component]
pub fn FoldersPage() -> impl IntoView {
    let app = use_app();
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
        <TopBar title=Signal::stored("Folders".to_owned()) />
        <div class="scroll">{rows}</div>
    }
}

/// Some of the songs on this device.
#[component]
fn OwnSongs(
    title: String,
    icon: Icon,
    pick: impl Fn(&[&Track]) -> Vec<Track> + Send + Sync + 'static,
) -> impl IntoView {
    let app = use_app();
    let songs = Memo::new(move |_| app.songs.with(|songs| select(songs, |songs| pick(songs))));
    view! { <SongsOf title=Signal::stored(title) songs icon empty="These songs are gone" /> }
}

#[component]
pub fn FolderPage(path: String) -> impl IntoView {
    let title = folder::name(&path).to_owned();
    let pick = move |songs: &[&Track]| {
        let folders = library::by_folder(songs);
        let songs = folders.get(path.as_str()).cloned();
        songs.map(copy).unwrap_or_default()
    };
    view! { <OwnSongs title icon=Icon::Folder pick /> }
}

#[component]
pub fn ArtistPage(name: Option<String>) -> impl IntoView {
    let title = name.clone().unwrap_or(UNKNOWN_ARTIST.to_owned());
    let pick = move |songs: &[&Track]| {
        library::by_artist(songs)
            .into_iter()
            .find(|(artist, _)| *artist == name.as_deref())
            .map(|(_, tracks)| copy(tracks))
            .unwrap_or_default()
    };
    view! { <OwnSongs title icon=Icon::Person pick /> }
}

#[component]
pub fn AlbumPage(track: TrackKey) -> impl IntoView {
    let app = use_app();
    let pick = move |songs: &[&Track]| {
        library::by_album(songs)
            .into_iter()
            .find(|album| album.tracks.iter().any(|song| song.key() == track))
            .map(|album| copy(album.tracks))
            .unwrap_or_default()
    };
    let title = app.songs.with_untracked(|songs| {
        let songs = pick(&songs.iter().collect::<Vec<_>>());
        songs.first().and_then(|song| song.album.clone())
    });
    view! { <OwnSongs title=title.unwrap_or("Album".to_owned()) icon=Icon::Album pick /> }
}
