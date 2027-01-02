//! The cover of the current song, or YouTube's player in its place.
//!
//! There is only one, and it lies above everything else. It moves to wherever the layout keeps
//! a slot for it, so that a cover can fly from the small player to the large one, and because
//! YouTube's player would start again if it were moved to another part of the page.

use leptos::{ev, html, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::app::{App, use_app};
use crate::parts::{Picture, icon_of};

/// Covers are loaded about this large.
const COVER: u32 = 544;
/// Notices changes that nobody has told about, such as a new text size.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// Handles only, like [`App`].
#[derive(Clone, Copy)]
pub struct Stage {
    node: NodeRef<html::Div>,
    last: StoredValue<Option<Place>>,
    /// The slots: in the small player, in the sidebar and in the large player.
    pub small: NodeRef<html::Div>,
    pub side: NodeRef<html::Div>,
    pub large: NodeRef<html::Div>,
    /// How far the large player has been pulled down.
    pub pulled: RwSignal<f64>,
}

/// A square in the window.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    left: i32,
    top: i32,
    size: i32,
}

/// Where the layout has put the slot, no matter how its parents are moving right now.
fn place_of(slot: NodeRef<html::Div>) -> Option<Place> {
    let slot: HtmlElement = slot.get_untracked()?.unchecked_into();
    let size = slot.offset_width();
    if size == 0 {
        return None;
    }
    let (mut left, mut top) = (0, 0);
    let mut next = Some(slot);
    while let Some(element) = next {
        left += element.offset_left();
        top += element.offset_top();
        next = element
            .offset_parent()
            .and_then(|parent| parent.dyn_into().ok());
    }
    Some(Place { left, top, size })
}

impl Stage {
    pub fn new() -> Self {
        Self {
            node: NodeRef::new(),
            last: StoredValue::new(None),
            small: NodeRef::new(),
            side: NodeRef::new(),
            large: NodeRef::new(),
            pulled: RwSignal::new(0.0),
        }
    }

    /// Goes to the right slot, at once or flying.
    fn settle(self, app: App, flies: bool) {
        let Some(node) = self.node.get_untracked() else {
            return;
        };
        let has_track = app.track.with_untracked(Option::is_some);
        let slot = if app.player_open.get_untracked() {
            self.large
        } else if app.is_wide.get_untracked() {
            self.side
        } else {
            self.small
        };
        let now = has_track.then(|| place_of(slot)).flatten();
        let before = self.last.get_value();
        if now == before {
            return;
        }
        self.last.set_value(now);
        let style = HtmlElement::style(&node);
        let set = |name: &str, value: &str| drop(style.set_property(name, value));
        let Some(now) = now else {
            set("visibility", "hidden");
            return;
        };
        let start = node.get_bounding_client_rect();
        set("visibility", "visible");
        set("width", &format!("{}px", now.size));
        set("height", &format!("{}px", now.size));
        set("transition", "none");
        if before.is_some() && flies {
            let (left, top) = (start.left(), start.top());
            let scale = start.width() / f64::from(now.size);
            set(
                "transform",
                &format!("translate({left}px,{top}px) scale({scale})"),
            );
            // Makes the browser notice the start before it is told about the end.
            let _ = node.offset_width();
            set("transition", "");
        }
        set(
            "transform",
            &format!("translate({}px,{}px)", now.left, now.top),
        );
    }

    /// Follows the large player while it is pulled down, or back up.
    fn follow_pull(self, pulled: f64) {
        let place = self.last.get_value().zip(self.node.get_untracked());
        let Some((place, node)) = place else { return };
        let style = HtmlElement::style(&node);
        let _ = style.set_property("transition", if pulled > 0.0 { "none" } else { "" });
        let top = f64::from(place.top) + pulled;
        let _ = style.set_property("transform", &format!("translate({}px,{top}px)", place.left));
    }
}

#[component]
pub fn StageView() -> impl IntoView {
    let app = use_app();
    let App { stage, online, .. } = app;
    let layout = Memo::new(move |_| {
        (
            app.player_open.get(),
            app.is_wide.get(),
            online.is_loaded.get(),
            app.track.with(Option::is_some),
        )
    });
    Effect::new(move || {
        // Reading it matters: a memo that is never read notices nothing.
        layout.get();
        // After the slots have changed.
        request_animation_frame(move || stage.settle(app, true));
    });
    Effect::watch(
        move || stage.pulled.get(),
        move |pulled, _, _| {
            if app.player_open.get_untracked() {
                stage.follow_pull(*pulled);
            }
        },
        false,
    );
    let _ = window_event_listener(ev::resize, move |_| stage.settle(app, false));
    set_interval(
        move || {
            if stage.pulled.get_untracked() == 0.0 {
                stage.settle(app, false);
            }
        },
        LOOK_EVERY,
    );
    let shows_video = move || online.is_loaded.get() && online.has_picture.get();
    view! {
        <div class="stage" node_ref=stage.node style:visibility="hidden">
            <Covers />
            <div class="frame" class:shown=shows_video>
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
        </div>
    }
}

/// The current cover, above the one from before until it has arrived.
#[component]
fn Covers() -> impl IntoView {
    let app = use_app();
    let cover = Memo::new(move |_| {
        app.track.with(|track| {
            let track = track.as_ref()?;
            Some((track.key(), (track.artwork.clone(), icon_of(track))))
        })
    });
    let layers = last_two(move || cover.get().map(|(_, look)| look));
    view! {
        <For each=move || layers.get() key=|(id, _)| *id let((_, (artwork, fallback)))>
            <div class="cover-layer">
                <Picture artwork fallback size=COVER />
            </div>
        </For>
    }
}

pub type Layers<T> = RwSignal<Vec<(u32, T)>>;

/// The last two values, each with a number, to fade from one to the other.
pub fn last_two<T: Clone + Send + Sync + 'static>(
    value: impl Fn() -> Option<T> + Send + Sync + 'static,
) -> Layers<T> {
    let layers: Layers<T> = RwSignal::new(Vec::new());
    Effect::new(move |count: Option<u32>| {
        let count = count.unwrap_or(0) + 1;
        if let Some(value) = value() {
            layers.update(|layers| {
                layers.push((count, value));
                let extra = layers.len().saturating_sub(2);
                layers.drain(..extra);
            });
        }
        count
    });
    layers
}
