//! Swiping with a finger or the mouse.

use leptos::{ev, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::Element;

/// A finger that moves less is only touching.
const TOUCH: f64 = 8.0;
/// A swipe counts from this distance, or if it is fast.
const FAR: f64 = 90.0;
const NEAR: f64 = 24.0;
/// Pixels per millisecond.
const FAST: f64 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy)]
struct Start {
    x: f64,
    y: f64,
    time: f64,
    /// Decided by the first movement, as nobody swipes in two directions.
    is_sideways: Option<bool>,
}

/// Connect all its functions to the events of one element, whose CSS must turn off the
/// browser's own `touch-action`.
#[derive(Clone, Copy)]
pub struct Swipe {
    start: StoredValue<Option<Start>>,
    was_swipe: StoredValue<bool>,
    /// How far it is from the start, in one direction only.
    pub by: RwSignal<(f64, f64)>,
}

impl Swipe {
    pub fn new() -> Self {
        Self {
            start: StoredValue::new(None),
            was_swipe: StoredValue::new(false),
            by: RwSignal::new((0.0, 0.0)),
        }
    }

    pub fn begin(self, event: &ev::PointerEvent) {
        self.was_swipe.set_value(false);
        self.start.set_value(Some(Start {
            x: event.client_x().into(),
            y: event.client_y().into(),
            time: event.time_stamp(),
            is_sideways: None,
        }));
    }

    pub fn follow(self, event: &ev::PointerEvent) {
        let Some(mut start) = self.start.get_value() else {
            return;
        };
        let x = f64::from(event.client_x()) - start.x;
        let y = f64::from(event.client_y()) - start.y;
        if start.is_sideways.is_none() {
            if x.hypot(y) < TOUCH {
                return;
            }
            start.is_sideways = Some(x.abs() > y.abs());
            self.start.set_value(Some(start));
            self.was_swipe.set_value(true);
            // Goes on when the finger leaves the element.
            if let Some(element) = event
                .current_target()
                .and_then(|target| target.dyn_into::<Element>().ok())
            {
                let _ = element.set_pointer_capture(event.pointer_id());
            }
        }
        let is_sideways = start.is_sideways == Some(true);
        self.by.set(if is_sideways { (x, 0.0) } else { (0.0, y) });
    }

    /// The finger was lifted. Returns where it has swiped to, if it has.
    pub fn end(self, event: &ev::PointerEvent) -> Option<Way> {
        let start = self.start.get_value()?;
        let (x, y) = self.by.get_untracked();
        self.cancel();
        let distance = x.abs().max(y.abs());
        let speed = distance / (event.time_stamp() - start.time).max(1.0);
        if distance < FAR && (distance < NEAR || speed < FAST) {
            return None;
        }
        Some(match (x, y) {
            (x, 0.0) if x < 0.0 => Way::Left,
            (_, 0.0) => Way::Right,
            (_, y) if y < 0.0 => Way::Up,
            _ => Way::Down,
        })
    }

    pub fn cancel(self) {
        self.start.set_value(None);
        if self.by.get_untracked() != (0.0, 0.0) {
            self.by.set((0.0, 0.0));
        }
    }

    /// Browsers also report a click after a swipe. That one means nothing.
    pub fn was_swipe(self) -> bool {
        self.was_swipe.get_value()
    }
}
