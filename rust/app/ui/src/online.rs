//! Online songs: what plays, and YouTube's player on the screen.

use leptos::{ev, html, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::Element;
use zofio_core::OnlinePlayer;
use zofio_core::youtube::{FrameCommand, FrameMessage};

use crate::app::{App, use_app};
use crate::bridge;

/// Marks where YouTube's player goes. The player itself lies on top, because it would start
/// again if it were moved to another part of the page.
const SLOT: &str = "video-slot";

/// Handles only, like [`App`].
#[derive(Clone, Copy)]
pub struct Online {
    pub player: StoredValue<OnlinePlayer>,
    /// Whether an online song is loaded. Songs on the device do not play then.
    pub is_active: RwSignal<bool>,
    /// Address of the page with YouTube's player.
    pub page: RwSignal<Option<String>>,
    frame: NodeRef<html::Iframe>,
    /// The song that similar ones were last looked for.
    pub extended: StoredValue<Option<String>>,
}

impl Online {
    pub fn new() -> Self {
        Self {
            player: StoredValue::new(OnlinePlayer::default()),
            is_active: RwSignal::new(false),
            page: RwSignal::new(None),
            frame: NodeRef::new(),
            extended: StoredValue::new(None),
        }
    }

    fn origin(self) -> Option<String> {
        let page = self.page.get_untracked()?;
        let host = page.split('/').nth(2)?;
        Some(format!("http://{host}"))
    }

    /// Some systems start videos only during a click, so this must not wait for anything.
    pub fn send(self, command: Option<FrameCommand>) {
        let send = || {
            let command = bridge::to_js(&command?).ok()?;
            let window = self.frame.get_untracked()?.content_window()?;
            window.post_message(&command, &self.origin()?).ok()
        };
        let _ = send();
    }

    /// Calls `handle` with every message from the player's page.
    pub fn listen(self, handle: impl Fn(FrameMessage) + 'static) {
        let _ = window_event_listener(ev::message, move |event| {
            if Some(event.origin()) == self.origin()
                && let Ok(message) = serde_wasm_bindgen::from_value(event.data())
            {
                handle(message);
            }
        });
    }
}

/// Keeps room for YouTube's player.
#[component]
pub fn VideoSlot(#[prop(optional)] class: &'static str) -> impl IntoView {
    view! { <div class=format!("{SLOT} {class}")></div> }
}

type Place = [f64; 4];

/// The visible slot that is furthest in front.
fn slot() -> Option<Place> {
    let slots = document().query_selector_all(&format!(".{SLOT}")).ok()?;
    (0..slots.length())
        .rev()
        .filter_map(|index| slots.item(index)?.dyn_into::<Element>().ok())
        .map(|slot| slot.get_bounding_client_rect())
        .find(|area| area.width() > 0.0)
        .map(|area| [area.left(), area.top(), area.width(), area.height()])
}

/// YouTube's player. It stays on the page, so that it is ready when a song is chosen.
#[component]
pub fn VideoFrame() -> impl IntoView {
    let App { online, .. } = use_app();
    let place = RwSignal::new(None::<Place>);
    let is_following = StoredValue::new(false);
    fn follow(online: Online, place: RwSignal<Option<Place>>, is_following: StoredValue<bool>) {
        let now = online.is_active.get_untracked().then(slot).flatten();
        if place.get_untracked() != now {
            place.set(now);
        }
        let go_on = online.is_active.get_untracked();
        is_following.set_value(go_on);
        if go_on {
            request_animation_frame(move || follow(online, place, is_following));
        }
    }
    Effect::new(move || {
        if online.is_active.get() && !is_following.get_value() {
            follow(online, place, is_following);
        }
    });
    let side = move |index: usize| {
        move || {
            place
                .get()
                .map(|place| format!("{}px", place[index]))
                .unwrap_or_default()
        }
    };
    view! {
        <div
            class="video"
            class:shown=move || place.get().is_some()
            style:left=side(0)
            style:top=side(1)
            style:width=side(2)
            style:height=side(3)
        >
            {move || {
                online
                    .page
                    .get()
                    .map(|page| {
                        view! {
                            <iframe
                                node_ref=online.frame
                                src=page
                                title="YouTube player"
                                allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
                                allowfullscreen
                            ></iframe>
                        }
                    })
            }}
        </div>
    }
}
