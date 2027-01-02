//! Search: songs on YouTube Music and on the device, and all genres.

use std::sync::Arc;

use leptos::prelude::*;
use zofio_core::library;

use crate::app::{Loading, Page, Songs, use_app};
use crate::icon::{Glyph, Icon};
use crate::pages::{copy, select};
use crate::parts::{Empty, Missing, SearchBox, SongList, WaitingRows};

/// This many songs on the device come before the online ones.
const OWN: usize = 4;

#[component]
pub fn SearchPage() -> impl IntoView {
    let app = use_app();
    let is_searching = Memo::new(move |_| app.search.with(|text| !text.trim().is_empty()));
    let kind = move |name: &'static str, videos: bool| {
        let is_chosen = move || app.wants_videos.get() == videos;
        view! {
            <button
                class="chip"
                class:chosen=is_chosen
                aria-pressed=move || is_chosen().to_string()
                on:click=move |_| app.wants_videos.set(videos)
            >
                {name}
            </button>
        }
    };
    view! {
        <header class="page-top">
            <h1>"Search"</h1>
            <SearchBox query=app.search label="Songs and artists" />
        </header>
        <Show when=move || is_searching.get() fallback=Explore>
            <Show when=move || app.settings.with(|settings| settings.music_videos)>
                <div class="chips">{kind("Songs", false)} {kind("Music videos", true)}</div>
            </Show>
            <Results />
        </Show>
    }
}

#[component]
fn Results() -> impl IntoView {
    let app = use_app();
    let own = Memo::new(move |_| {
        let text = app.search.get();
        app.songs.with(|songs| {
            select(songs, |songs| {
                let mut found = library::search(songs, &text);
                found.truncate(OWN);
                copy(found)
            })
        })
    });
    let songs = Memo::new(move |_| -> Songs {
        let own = own.get();
        app.results.with(|results| match results {
            Loading::Done(online) => Arc::new(own.iter().chain(online.iter()).cloned().collect()),
            _ => own,
        })
    });
    // Without the songs, so that new ones only change the list.
    let state = Memo::new(move |_| {
        app.results.with(|results| match results {
            Loading::Waiting => Loading::Waiting,
            Loading::Failed(text) => Loading::Failed(text.clone()),
            Loading::Done(_) => Loading::Done(()),
        })
    });
    let has_songs = Memo::new(move |_| songs.with(|songs| !songs.is_empty()));
    move || match (state.get(), has_songs.get()) {
        (Loading::Waiting, false) => view! { <WaitingRows /> }.into_any(),
        (Loading::Failed(reason), false) => {
            view! { <Missing reason on_retry=move || app.search_again() /> }.into_any()
        }
        (Loading::Done(()), false) => {
            view! { <Empty icon=Icon::Search text="Nothing found" /> }.into_any()
        }
        (_, true) => view! { <SongList songs query=app.search alone=true /> }.into_any(),
    }
}

/// What to look at before anything is searched for.
#[component]
fn Explore() -> impl IntoView {
    let app = use_app();
    let genres = Memo::new(move |_| {
        app.home.with(|home| match home {
            Loading::Done(home) => home.genres.clone(),
            _ => Vec::new(),
        })
    });
    view! {
        <div class="scroll">
            <Show when=move || app.past_searches.with(|past| !past.is_empty())>
                <div class="section">
                    <h2>"Searched before"</h2>
                    <button class="chip" on:click=move |_| app.forget_searches()>
                        "Clear"
                    </button>
                </div>
                <div class="past">
                    <For each=move || app.past_searches.get() key=String::clone let(text)>
                        <button class="chip" on:click={
                            let text = text.clone();
                            move |_| app.search.set(text.clone())
                        }>
                            <Glyph icon=Icon::History />
                            <span dir="auto">{text.clone()}</span>
                        </button>
                    </For>
                </div>
            </Show>
            <Show when=move || genres.with(|genres| !genres.is_empty())>
                <div class="section">
                    <h2>"Languages, styles and moods"</h2>
                </div>
                <div class="genres">
                    {move || {
                        let genres = genres.get();
                        // Every tile gets a colour of its own.
                        let step = 360.0 / genres.len() as f64;
                        genres
                            .into_iter()
                            .enumerate()
                            .map(|(index, genre)| {
                                let title = genre.title.clone();
                                view! {
                                    <button
                                        class="genre"
                                        style=("--own", format!("{:.0}", index as f64 * step))
                                        on:click=move |_| app.open(Page::Genre(genre.clone()))
                                    >
                                        {title}
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
            </Show>
        </div>
    }
}
