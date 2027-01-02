//! Tells the window, and the system's media controls, what the player is doing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use zofio_audio::{Event, Player};
use zofio_core::ipc::{Notice, PlayerState, PlayerStatus, events};

use crate::keeper;

#[cfg(target_os = "android")]
use crate::android as system_controls;
#[cfg(desktop)]
use crate::media_keys as system_controls;

/// How often the position is sent while playing.
const POSITION_INTERVAL: Duration = Duration::from_millis(250);

/// Phones hide the window while music plays. Then nobody can see the position, and sending
/// it would only use up the battery.
static IS_WINDOW_HIDDEN: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "android")]
pub fn set_window_hidden(hidden: bool) {
    IS_WINDOW_HIDDEN.store(hidden, Ordering::Relaxed);
}

pub fn state(player: &Player) -> PlayerState {
    let now = player.snapshot();
    let millis = |time: Duration| time.as_millis() as u64;
    PlayerState {
        status: now.status,
        track: now.track,
        position_ms: millis(now.position),
        duration_ms: now.duration.map(millis),
        shuffle: now.shuffle,
        repeat: now.repeat,
        speed: now.speed,
        pitch: now.pitch,
        queue_revision: now.queue_revision,
        place: now.place,
        queue_length: player.queue_length(),
        on_air: now.on_air,
    }
}

/// Forwards everything the player reports until it shuts down.
pub fn report(app: AppHandle, player_events: Receiver<Event>) {
    std::thread::spawn(move || {
        // Where playback should be, to notice when the user has moved it.
        #[cfg(not(target_os = "ios"))]
        let mut last = (std::time::Instant::now(), PlayerState::default());
        loop {
            let error = match player_events.recv_timeout(POSITION_INTERVAL) {
                Ok(Event::TrackFailed { track, reason }) if track.is_station() => {
                    Some(format!("{}: {reason}", track.title))
                }
                Ok(Event::TrackFailed { track, reason }) => {
                    Some(format!("Skipped {}: {reason}", track.title))
                }
                Ok(Event::OutputFailed { reason }) => Some(format!("No sound: {reason}")),
                Ok(Event::Changed | Event::QueueEnded) => None,
                Err(RecvTimeoutError::Timeout) => {
                    let now = state(&app.state::<Player>());
                    keeper::follow(&app, &now);
                    #[cfg(not(target_os = "ios"))]
                    if was_moved(&last, &now) {
                        system_controls::update(&app, &now);
                        last = (std::time::Instant::now(), now.clone());
                        send(&app, events::PLAYER, now);
                        continue;
                    }
                    let is_hidden = IS_WINDOW_HIDDEN.load(Ordering::Relaxed);
                    if now.status == PlayerStatus::Playing && !is_hidden {
                        send(&app, events::PLAYER, now);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Some(text) = error {
                let is_error = true;
                send(&app, events::NOTICE, Notice { text, is_error });
            }
            let now = state(&app.state::<Player>());
            keeper::follow(&app, &now);
            #[cfg(not(target_os = "ios"))]
            {
                system_controls::update(&app, &now);
                last = (std::time::Instant::now(), now.clone());
            }
            send(&app, events::PLAYER, now);
        }
    });
}

/// The system counts the time itself, so it must be told about jumps.
#[cfg(not(target_os = "ios"))]
fn was_moved((since, then): &(std::time::Instant, PlayerState), now: &PlayerState) -> bool {
    let passed = match then.status {
        PlayerStatus::Playing => since.elapsed().as_millis() as f64 * then.speed,
        _ => 0.0,
    };
    (now.position_ms as f64 - then.position_ms as f64 - passed).abs() > 1000.0
}

pub fn send(app: &AppHandle, event: &str, payload: impl serde::Serialize + Clone) {
    // Fails only while the window is closing.
    let _ = app.emit(event, payload);
}
