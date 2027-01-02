//! Online songs: what plays, and the connection to YouTube's player.

use leptos::{ev, html, prelude::*};
use zofio_core::OnlinePlayer;
use zofio_core::youtube::{FrameCommand, FrameMessage};

use crate::bridge;

/// Handles only, like [`crate::app::App`].
#[derive(Clone, Copy)]
pub struct Online {
    pub player: StoredValue<OnlinePlayer>,
    /// Whether the current song is an online one. Songs on the device do not play then.
    pub is_active: RwSignal<bool>,
    /// Whether YouTube's player has the song, and must therefore be large enough.
    pub is_loaded: RwSignal<bool>,
    /// Whether YouTube's player shows something. Until then the cover is in its place.
    pub has_picture: RwSignal<bool>,
    /// Address of the page with YouTube's player.
    pub page: RwSignal<Option<String>>,
    pub frame: NodeRef<html::Iframe>,
    /// The song that similar ones were last looked for.
    pub extended: StoredValue<Option<String>>,
}

impl Online {
    pub fn new() -> Self {
        Self {
            player: StoredValue::new(OnlinePlayer::default()),
            is_active: RwSignal::new(false),
            is_loaded: RwSignal::new(false),
            has_picture: RwSignal::new(false),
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

    /// Some systems start songs only during a click, so this must not wait for anything.
    pub fn send(self, command: Option<FrameCommand>) {
        if matches!(command, Some(FrameCommand::Load { .. })) && !self.is_loaded.get_untracked() {
            self.has_picture.set(false);
        }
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
