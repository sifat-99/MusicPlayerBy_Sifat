//! The frame around every page: navigation, messages and the small player.

use leptos::{ev, prelude::*};
use wasm_bindgen::JsCast;

use crate::app::{App, Page, use_app};
use crate::color;
use crate::home::{HomePage, PlaylistPage};
use crate::icon::{Glyph, Icon};
use crate::online::{VideoFrame, VideoSlot};
use crate::pages::{
    AlbumPage, ArtistPage, FavoritesPage, FolderPage, FoldersPage, LibraryPage, SongsPage,
};
use crate::player::{MiniPlayer, PlayerScreen};
use crate::settings::{EffectsPage, SettingsPage};

const TABS: [(Page, Icon, &str); 4] = [
    (Page::Home, Icon::Home, "Home"),
    (Page::Songs, Icon::Note, "Songs"),
    (Page::Library, Icon::Library, "Library"),
    (Page::Folders, Icon::Folder, "Folders"),
];
/// On phones these are buttons on the Home page instead.
const MORE: [(Page, Icon, &str); 2] = [
    (Page::Favorites, Icon::Heart, "Favorites"),
    (Page::Settings, Icon::Settings, "Settings"),
];

#[component]
pub fn Shell() -> impl IntoView {
    let app = App::start();
    provide_context(app);
    listen_to_keys(app);
    // On the whole page, because text sizes follow the root element.
    Effect::new(move || {
        let (accent, scale) = app.settings.with(|s| (s.accent_color, s.font_scale));
        if let Some(root) = document().document_element() {
            let style = format!(
                "{};font-size:{}px",
                color::css_variables(accent),
                16.0 * scale
            );
            let _ = root.set_attribute("style", &style);
        }
    });
    view! {
        <div class="shell" inert=move || app.player_open.get()>
            <nav class="sidebar" aria-label="Main">
                <div class="brand">
                    <Glyph icon=Icon::Waves />
                    "ZOFIO"
                </div>
                <Links links=&TABS />
                <hr />
                <Links links=&MORE />
                <Show when=move || app.online.is_active.get()>
                    <VideoSlot />
                </Show>
            </nav>
            <main class="page">
                {move || match app.page() {
                    Page::Home => view! { <HomePage /> }.into_any(),
                    Page::Songs => view! { <SongsPage /> }.into_any(),
                    Page::Library => view! { <LibraryPage /> }.into_any(),
                    Page::Folders => view! { <FoldersPage /> }.into_any(),
                    Page::Favorites => view! { <FavoritesPage /> }.into_any(),
                    Page::Settings => view! { <SettingsPage /> }.into_any(),
                    Page::Effects { .. } => view! { <EffectsPage /> }.into_any(),
                    Page::Folder(path) => view! { <FolderPage path /> }.into_any(),
                    Page::Artist(name) => view! { <ArtistPage name /> }.into_any(),
                    Page::Album(track) => view! { <AlbumPage track /> }.into_any(),
                    Page::Playlist(playlist) => view! { <PlaylistPage playlist /> }.into_any(),
                }}
            </main>
            <MiniPlayer />
            <nav class="tabs" aria-label="Main">
                <Links links=&TABS />
            </nav>
        </div>
        <Show when=move || app.player_open.get()>
            <PlayerScreen />
        </Show>
        <VideoFrame />
        <div
            class="notices"
            class:above-video=move || app.online.is_active.get() && !app.player_open.get()
            role="status"
        >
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
        </div>
    }
}

#[component]
fn Links(links: &'static [(Page, Icon, &'static str)]) -> impl IntoView {
    let app = use_app();
    links
        .iter()
        .map(|(page, icon, name)| {
            let is_open = Memo::new(move |_| app.section() == *page);
            view! {
                <button
                    class="link"
                    class:open=is_open
                    aria-current=move || is_open.get().then_some("page")
                    on:click=move |_| app.show_section(page.clone())
                >
                    <Glyph icon=*icon />
                    <span>{*name}</span>
                </button>
            }
        })
        .collect_view()
}

/// Space plays and pauses. Escape closes the player, or goes back.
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
            "Escape" if app.player_open.get_untracked() => app.player_open.set(false),
            "Escape" if !is_typing => app.go_back(),
            _ => {}
        }
    });
}
