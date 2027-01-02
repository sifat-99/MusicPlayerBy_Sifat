//! The user's YouTube account: logging in and out, and their playlists. All of it is optional.

use leptos::prelude::*;
use zofio_core::ipc::OutsidePage;
use zofio_core::youtube::OnlinePlaylist;

use crate::app::{App, Page, use_app};
use crate::icon::{Glyph, Icon};
use crate::pages::GroupRow;
use crate::parts::count;
use crate::sheet::Sheet;

/// Likes come first and have no picture of their own.
pub fn icon_of(list: &OnlinePlaylist) -> Icon {
    if list.id == "LL" {
        Icon::Heart
    } else {
        Icon::Library
    }
}

pub fn length_of(list: &OnlinePlaylist) -> String {
    // Not all of it has to be music.
    list.length
        .map_or("On YouTube".to_owned(), |length| count(length, "video"))
}

fn begin_login(app: App) {
    if app.login.with_untracked(|login| login.needs_client) {
        app.sheet.set(Some(Sheet::GoogleClient));
    } else {
        app.log_in(None);
    }
}

#[component]
fn LoginButton() -> impl IntoView {
    let app = use_app();
    view! {
        <Show
            when=move || app.is_logging_in.get()
            fallback=move || {
                view! {
                    <button class="button quiet" on:click=move |_| begin_login(app)>
                        <Glyph icon=Icon::Person />
                        "Log in with Google"
                    </button>
                }
            }
        >
            <span class="waiting">
                {move || {
                    if app.is_phone.get() { "Waiting for Google…" } else { "Go on in the browser…" }
                }}
            </span>
            <Show when=move || !app.is_phone.get()>
                <button class="button quiet" on:click=move |_| app.stop_login()>
                    "Cancel"
                </button>
            </Show>
        </Show>
    }
}

/// For the settings.
#[component]
pub fn AccountPanel() -> impl IntoView {
    let app = use_app();
    let account = Memo::new(move |_| app.login.with(|login| login.account.clone()));
    move || match account.get() {
        Some(account) => {
            let name = account.name.unwrap_or("Your Google account".to_owned());
            let lists = count(account.playlists.len(), "playlist");
            view! {
                <p class="line">
                    <Glyph icon=Icon::Person />
                    <span class="line-text" dir="auto">
                        {name}
                        <small>{lists}</small>
                    </span>
                    <button class="button quiet" on:click=move |_| app.log_out()>
                        "Log out"
                    </button>
                </p>
                <p class="setting">
                    "ZOFIO can only read your playlists and likes, and asks for them again after a "
                    "few hours. Logging out deletes them from this device."
                </p>
                <div class="actions">
                    <button
                        class="button quiet"
                        on:click=move |_| app.open_outside(OutsidePage::GooglePermissions)
                    >
                        "See what apps may do in your Google account"
                    </button>
                </div>
            }
            .into_any()
        }
        None => view! {
            <p class="setting">
                "Log in to see your own playlists and liked music here. You do not have to: "
                "everything else works without it."
            </p>
            <div class="actions">
                <LoginButton />
                <Show when=move || {
                    !app.is_phone.get() && !app.is_logging_in.get()
                        && !app.login.with(|login| login.needs_client)
                }>
                    <button
                        class="button quiet"
                        on:click=move |_| app.sheet.set(Some(Sheet::GoogleClient))
                    >
                        "Use another client ID"
                    </button>
                </Show>
            </div>
        }
        .into_any(),
    }
}

/// For the library: the playlists, or a way to get them.
#[component]
pub fn AccountRows() -> impl IntoView {
    let app = use_app();
    let playlists = Memo::new(move |_| {
        app.login
            .with(|login| Some(login.account.as_ref()?.playlists.clone()))
    });
    view! {
        <div class="section">
            <h2>"On YouTube"</h2>
        </div>
        {move || match playlists.get() {
            Some(playlists) => {
                playlists
                    .into_iter()
                    .map(|list| {
                        view! {
                            <GroupRow
                                title=list.title.clone()
                                detail=length_of(&list)
                                artwork=list.artwork.clone()
                                icon=icon_of(&list)
                                page=Page::AccountPlaylist(list)
                            />
                        }
                    })
                    .collect_view()
                    .into_any()
            }
            None => {
                view! {
                    <p class="hint">"Your own playlists and liked music, if you log in."</p>
                    <div class="hint-buttons">
                        <LoginButton />
                    </div>
                }
                    .into_any()
            }
        }}
    }
}
