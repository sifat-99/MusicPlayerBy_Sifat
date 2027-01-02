//! Radio stations from all over the world. They play on with the screen locked.

use leptos::prelude::*;
use zofio_core::radio::StationChoice;

use crate::app::{Loading, Page, Songs, TYPING_TIME, use_app};
use crate::icon::{Glyph, Icon};
use crate::parts::{Empty, Missing, SearchBox, SongList, TopBar, WaitingRows};

/// What [`Page::Radio`] can begin with.
const CHOICES: [&str; 8] = [
    "Bangla",
    "Hindi",
    "Bollywood",
    "Popular",
    "Pop",
    "Lo-fi",
    "Classical",
    "News",
];

fn choice_of(name: &str) -> StationChoice {
    let tag = |tag: &str| StationChoice::Tag(tag.to_owned());
    match name {
        "Bangla" => StationChoice::Language("bengali".to_owned()),
        "Hindi" => StationChoice::Language("hindi".to_owned()),
        "Popular" => StationChoice::Everything,
        "Lo-fi" => tag("lofi"),
        other => tag(&other.to_lowercase()),
    }
}

#[component]
pub fn RadioPage(choice: usize) -> impl IntoView {
    let app = use_app();
    let chosen = RwSignal::new(CHOICES[choice.min(CHOICES.len() - 1)]);
    let query = RwSignal::new(String::new());
    let stations = RwSignal::new(Loading::<Songs>::Waiting);
    // An earlier search may be answered after a later one, so each has a place of its own.
    let current = RwSignal::new(stations);
    let wanted = Memo::new(move |_| {
        let name = query.with(|text| text.trim().to_owned());
        if name.is_empty() {
            choice_of(chosen.get())
        } else {
            StationChoice::Name(name)
        }
    });
    let load = move |choice: StationChoice| {
        let stations = RwSignal::new(Loading::Waiting);
        current.set(stations);
        app.load_stations(choice, stations);
    };
    let waiting = StoredValue::new(None::<TimeoutHandle>);
    Effect::new(move || {
        let choice = wanted.get();
        if let Some(waiting) = waiting.get_value() {
            waiting.clear();
        }
        if matches!(choice, StationChoice::Name(_)) {
            current.set(RwSignal::new(Loading::Waiting));
            let search = set_timeout_with_handle(move || load(choice), TYPING_TIME);
            waiting.set_value(search.ok());
        } else {
            load(choice);
        }
    });
    on_cleanup(move || {
        if let Some(waiting) = waiting.get_value() {
            waiting.clear();
        }
    });
    let chips = CHOICES.map(|name| {
        let is_chosen = move || chosen.get() == name && query.with(String::is_empty);
        view! {
            <button
                class="chip"
                class:chosen=is_chosen
                aria-pressed=move || is_chosen().to_string()
                on:click=move |_| {
                    query.set(String::new());
                    chosen.set(name);
                }
            >
                {name}
            </button>
        }
    });
    view! {
        <TopBar title=Signal::stored("Radio".to_owned()) />
        <SearchBox query label="Search stations" />
        <div class="chips">{chips.collect_view()}</div>
        {move || match current.get().get() {
            Loading::Waiting => view! { <WaitingRows /> }.into_any(),
            Loading::Failed(reason) => {
                view! { <Missing reason on_retry=move || load(wanted.get_untracked()) /> }
                    .into_any()
            }
            Loading::Done(stations) if stations.is_empty() => {
                view! { <Empty icon=Icon::Radio text="No station found" /> }.into_any()
            }
            Loading::Done(stations) => {
                view! { <SongList songs=Signal::stored(stations) /> }.into_any()
            }
        }}
    }
}

/// Ways to the radio, for Home.
#[component]
pub fn RadioShelf() -> impl IntoView {
    let app = use_app();
    let chips = CHOICES.into_iter().enumerate().map(|(choice, name)| {
        view! {
            <button class="chip" on:click=move |_| app.open(Page::Radio(choice))>
                <Glyph icon=Icon::Radio />
                {name}
            </button>
        }
    });
    view! {
        <div class="section">
            <h2>"Radio"</h2>
        </div>
        <p class="hint">"Live stations. They play on when the screen is locked."</p>
        <div class="chips">{chips.collect_view()}</div>
    }
}
