//! The frame around every page: navigation, messages, and the layers above each other.

use leptos::{ev, prelude::*};
use wasm_bindgen::JsCast;

use crate::app::{App, OpenPage, Page, Tab, use_app};
use crate::home::HomePage;
use crate::icon::{Glyph, Icon};
use crate::pages::{
    AccountPlaylistPage, AlbumPage, AlbumsPage, ArtistPage, ArtistsPage, FavoritesPage, FolderPage,
    FoldersPage, GenrePage, LibraryPage, MixPage, PlaylistPage, RecentPage, SongsPage,
};
use crate::player::{Deck, PlayerScreen};
use crate::radio::RadioPage;
use crate::search::SearchPage;
use crate::settings::{EffectsPage, SettingsPage};
use crate::sheet::SheetView;
use crate::stage::{StageView, last_two};

const TABS: [(Tab, Icon, &str); 3] = [
    (Tab::Home, Icon::Home, "Home"),
    (Tab::Search, Icon::Search, "Search"),
    (Tab::Library, Icon::Library, "Library"),
];

#[component]
pub fn Shell() -> impl IntoView {
    let app = App::start();
    provide_context(app);
    listen_to_keys(app);
    // On the whole page, because text sizes follow the root element.
    Effect::new(move || {
        let scale = app.settings.with(|settings| settings.font_scale);
        let mood = app.mood.get().css();
        if let Some(root) = document().document_element() {
            let style = format!("{mood};font-size:{}px", 16.0 * scale);
            let _ = root.set_attribute("style", &style);
        }
    });
    view! {
        <Air />
        <div class="shell" class:behind=app.player_open inert=app.player_open>
            <nav class="side" aria-label="Main">
                <span class="brand">
                    <Glyph icon=Icon::Waves />
                    "ZOFIO"
                </span>
                <Tabs />
                <div class="slot" node_ref=app.stage.side></div>
            </nav>
            <main>{TABS.map(|(tab, ..)| view! { <Pane tab /> }).collect_view()}</main>
            <nav class="tabs" aria-label="Main">
                <Tabs />
            </nav>
        </div>
        <SheetView />
        <Deck />
        <PlayerScreen />
        <StageView />
        <div class="notices" role="status">
            {move || {
                app.notice
                    .get()
                    .map(|notice| {
                        view! {
                            <p class="notice" class:error=notice.is_error>
                                {notice.text}
                            </p>
                        }
                    })
            }}
            // It may take a while, so it must not be in front of YouTube's player.
            <Show when=move || {
                app.progress.with(Option::is_some) && app.notice.with(Option::is_none)
                    && !app.player_open.get()
            }>
                <p class="notice working">
                    {move || {
                        let now = app.progress.get().unwrap_or_default();
                        format!("Finding the songs: {} of {}", now.done, now.total)
                    }}
                </p>
            </Show>
        </div>
    }
}

/// The light behind everything. It changes slowly from one song to the next.
#[component]
fn Air() -> impl IntoView {
    let app = use_app();
    let layers = last_two(move || Some(app.mood.get()));
    view! {
        <For each=move || layers.get() key=|(id, _)| *id let((_, mood))>
            <div class="air" style=mood.css()></div>
        </For>
    }
}

#[component]
fn Tabs() -> impl IntoView {
    let app = use_app();
    let open = Memo::new(move |_| {
        let open = app.tab.get();
        TABS.iter().position(|(tab, ..)| *tab == open).unwrap_or(0)
    });
    view! {
        <div class="tab-row" style=("--open", move || open.get().to_string())>
            <i class="tab-light"></i>
            {TABS
                .map(|(tab, icon, name)| {
                    let is_open = Memo::new(move |_| app.tab.get() == tab);
                    view! {
                        <button
                            class="tab"
                            class:open=is_open
                            aria-current=move || is_open.get().then_some("page")
                            on:click=move |_| {
                                if is_open.get_untracked() {
                                    scroll_up();
                                }
                                app.show_tab(tab);
                            }
                        >
                            <Glyph icon />
                            <span>{name}</span>
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// Goes to the top of the page that is open.
fn scroll_up() {
    let area = document()
        .query_selector(".pane.open > .leaf:not(.covered) .scroll")
        .ok()
        .flatten();
    if let Some(area) = area {
        let way = web_sys::ScrollToOptions::new();
        way.set_top(0.0);
        way.set_behavior(web_sys::ScrollBehavior::Smooth);
        area.scroll_to_with_scroll_to_options(&way);
    }
}

/// A tab's main page and the pages opened from it. They all stay as they are while others are
/// in front, so that going back shows exactly what was there.
#[component]
fn Pane(tab: Tab) -> impl IntoView {
    let app = use_app();
    let is_open = Memo::new(move |_| app.tab.get() == tab);
    let pages = Memo::new(move |_| {
        app.pages.with(|pages| {
            let pages = pages.iter().filter(|page| page.tab == tab);
            pages.cloned().collect::<Vec<OpenPage>>()
        })
    });
    let is_covered = Memo::new(move |_| pages.with(|pages| pages.iter().any(|p| !p.is_leaving)));
    view! {
        <div class="pane" class:open=is_open inert=move || !is_open.get()>
            <div class="leaf" class:covered=is_covered>
                {match tab {
                    Tab::Home => view! { <HomePage /> }.into_any(),
                    Tab::Search => view! { <SearchPage /> }.into_any(),
                    Tab::Library => view! { <LibraryPage /> }.into_any(),
                }}
            </div>
            <For each=move || pages.get() key=|page| page.id let(page)>
                {
                    let id = page.id;
                    // Whether it is going away, and whether another page is in front of it.
                    let state = Memo::new(move |_| {
                        pages
                            .with(|pages| {
                                let own = pages.iter().position(|page| page.id == id);
                                own.map_or(
                                    (true, false),
                                    |own| {
                                        let after = &pages[own + 1..];
                                        (pages[own].is_leaving, after.iter().any(|p| !p.is_leaving))
                                    },
                                )
                            })
                    });
                    view! {
                        <div
                            class="leaf opened"
                            class:leaving=move || state.get().0
                            class:covered=move || state.get().1
                        >
                            <PageView page=page.page />
                        </div>
                    }
                }
            </For>
        </div>
    }
}

#[component]
fn PageView(page: Page) -> impl IntoView {
    match page {
        Page::Genre(genre) => view! { <GenrePage genre /> }.into_any(),
        Page::Mix(mix) => view! { <MixPage mix /> }.into_any(),
        Page::AccountPlaylist(list) => view! { <AccountPlaylistPage list /> }.into_any(),
        Page::Radio(choice) => view! { <RadioPage choice /> }.into_any(),
        Page::Favorites => view! { <FavoritesPage /> }.into_any(),
        Page::Recent => view! { <RecentPage /> }.into_any(),
        Page::Playlist(id) => view! { <PlaylistPage id /> }.into_any(),
        Page::Songs => view! { <SongsPage /> }.into_any(),
        Page::Artists => view! { <ArtistsPage /> }.into_any(),
        Page::Albums => view! { <AlbumsPage /> }.into_any(),
        Page::Folders => view! { <FoldersPage /> }.into_any(),
        Page::Folder(path) => view! { <FolderPage path /> }.into_any(),
        Page::Artist(name) => view! { <ArtistPage name /> }.into_any(),
        Page::Album(track) => view! { <AlbumPage track /> }.into_any(),
        Page::Settings => view! { <SettingsPage /> }.into_any(),
        Page::Effects => view! { <EffectsPage /> }.into_any(),
    }
}

/// Space plays and pauses. Escape closes what is in front, or goes back.
fn listen_to_keys(app: App) {
    let _ = window_event_listener(ev::keydown, move |event| {
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .map(|element| element.tag_name());
        let is_typing = target.as_deref() == Some("INPUT");
        let is_button = target.as_deref() == Some("BUTTON");
        match event.key().as_str() {
            " " if !is_typing && !is_button && !event.repeat() => {
                event.prevent_default();
                app.play_or_pause();
            }
            "Escape" if app.sheet.with_untracked(Option::is_some) => app.sheet.set(None),
            "Escape" if app.player_open.get_untracked() => app.player_open.set(false),
            "Escape" if !is_typing => app.go_back(),
            _ => {}
        }
    });
}
