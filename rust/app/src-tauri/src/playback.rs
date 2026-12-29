//! Tells the window, and the system's media controls, what the player is doing.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use zofio_audio::{Event, Player};
use zofio_core::ipc::{Notice, PlayerState, PlayerStatus, events};

/// How often the position is sent while playing.
const POSITION_INTERVAL: Duration = Duration::from_millis(250);

pub fn state(player: &Player) -> PlayerState {
    let now = player.snapshot();
    let millis = |time: Duration| time.as_millis() as u64;
    PlayerState {
        status: now.status,
        track: now.track,
        position_ms: millis(now.position),
        duration_ms: now.duration.map(millis),
        shuffle: now.shuffle,
        speed: now.speed,
        pitch: now.pitch,
        queue_revision: now.queue_revision,
        place: now.place,
        queue_length: player.queue_length(),
    }
}

/// Forwards everything the player reports until it shuts down.
pub fn report(app: AppHandle, player_events: Receiver<Event>) {
    std::thread::spawn(move || {
        // Where playback should be, to notice when the user has moved it.
        #[cfg(desktop)]
        let mut last = (std::time::Instant::now(), PlayerState::default());
        loop {
            let error = match player_events.recv_timeout(POSITION_INTERVAL) {
                Ok(Event::TrackFailed { track, reason }) => {
                    Some(format!("Skipped {}: {reason}", track.title))
                }
                Ok(Event::OutputFailed { reason }) => Some(format!("No sound: {reason}")),
                Ok(Event::Changed | Event::QueueEnded) => None,
                Err(RecvTimeoutError::Timeout) => {
                    let now = state(&app.state::<Player>());
                    #[cfg(desktop)]
                    if was_moved(&last, &now) {
                        crate::media_keys::update(&app, &now);
                        last = (std::time::Instant::now(), now.clone());
                        send(&app, events::PLAYER, now);
                        continue;
                    }
                    if now.status == PlayerStatus::Playing {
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
            #[cfg(desktop)]
            {
                crate::media_keys::update(&app, &now);
                last = (std::time::Instant::now(), now.clone());
            }
            send(&app, events::PLAYER, now);
        }
    });
}

/// The system counts the time itself, so it must be told about jumps.
#[cfg(desktop)]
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
