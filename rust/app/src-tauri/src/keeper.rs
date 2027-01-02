//! Remembers what plays, so that the app goes on from there after it was closed.
//!
//! Songs on the device are followed here. Online songs play in the window, which reports them.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, State};
use zofio_audio::Player;
use zofio_core::ipc::{PlayerState, PlayerStatus, events};
use zofio_core::{Listening, Session, Track};

use crate::library::Library;
use crate::playback;

/// How often the position is saved during playback. Pausing and leaving save it at once.
const SAVE_EVERY: Duration = Duration::from_secs(10);
/// How many songs Home needs of those played last.
pub const RECENT: usize = 30;

#[derive(Default)]
pub struct Keeper {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    owner: Option<Owner>,
    /// What the device's player did when it was last saved.
    last: PlayerState,
    saved_at: Option<Instant>,
    listening: Listening,
}

/// Whose session is saved.
#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Device,
    Online,
}

impl Keeper {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Loads what played when the app was closed.
pub fn restore(app: &AppHandle) {
    let Some(session) = app.state::<Library>().session() else {
        return;
    };
    let keeper = app.state::<Keeper>();
    if session.is_online() {
        keeper.lock().owner = Some(Owner::Online);
    } else {
        keeper.lock().owner = Some(Owner::Device);
        app.state::<Player>().restore(session);
    }
}

/// What the window has to go on with, if that is an online song. Android may close the window
/// and open a new one while the app itself keeps running.
pub fn online_session(keeper: &Keeper, library: &Library) -> Option<Session> {
    let is_online = keeper.lock().owner == Some(Owner::Online);
    is_online.then(|| library.session()).flatten()
}

/// Saves what the device's player does now, if something has changed or some time has passed.
pub fn follow(app: &AppHandle, now: &PlayerState) {
    let library = app.state::<Library>();
    let keeper = app.state::<Keeper>();
    let mut inner = keeper.lock();
    if let Some(song) = inner.listening.hear(now) {
        remember(app, &song);
    }
    let last = &inner.last;
    let is_new = last.queue_revision != now.queue_revision
        || (last.speed, last.pitch) != (now.speed, now.pitch);
    let is_moved = last.status != now.status
        || last.place != now.place
        || inner
            .saved_at
            .is_none_or(|time| time.elapsed() >= SAVE_EVERY);
    if now.track.is_none() {
        // Online songs may have taken over. Then their session must stay.
        if inner.owner == Some(Owner::Device) && is_new {
            inner.owner = None;
            report(library.save_session(None));
        }
    } else if is_new {
        inner.owner = Some(Owner::Device);
        report(library.save_session(app.state::<Player>().session().as_ref()));
    } else if is_moved && inner.owner == Some(Owner::Device) {
        report(library.save_progress(now.place, now.position_ms));
    } else {
        return;
    }
    inner.last = now.clone();
    inner.saved_at = Some(Instant::now());
}

/// Saves the exact position, before the app may be closed.
pub fn save_now(app: &AppHandle) {
    let now = playback::state(&app.state::<Player>());
    let keeper = app.state::<Keeper>();
    if now.track.is_some() && keeper.lock().owner == Some(Owner::Device) {
        let library = app.state::<Library>();
        report(library.save_progress(now.place, now.position_ms));
    }
}

/// Nobody can do anything about a failure, and the music plays on.
fn report(saved: Result<(), zofio_library::StoreError>) {
    if let Err(error) = saved {
        eprintln!("Playback could not be saved: {error}");
    }
}

fn remember(app: &AppHandle, song: &Track) {
    match app.state::<Library>().add_to_history(song) {
        Ok(recent) => playback::send(app, events::RECENT, recent),
        Err(error) => report(Err(error)),
    }
}

/// Saves what the window plays. `None` after the user has stopped it.
#[tauri::command]
pub fn save_online_session(
    keeper: State<Keeper>,
    library: State<Library>,
    session: Option<Session>,
) {
    let mut inner = keeper.lock();
    if session.is_none() && inner.owner != Some(Owner::Online) {
        return;
    }
    inner.owner = session.as_ref().map(|_| Owner::Online);
    report(library.save_session(session.as_ref()));
}

#[tauri::command]
pub fn save_online_progress(
    keeper: State<Keeper>,
    library: State<Library>,
    place: usize,
    position_ms: u64,
) {
    if keeper.lock().owner == Some(Owner::Online) {
        report(library.save_progress(place, position_ms));
    }
}

/// An online song was played long enough to be remembered.
#[tauri::command]
pub fn played_online(app: AppHandle, track: Track) {
    remember(&app, &track);
}

/// Pauses after some time.
#[derive(Default)]
pub struct SleepTimer {
    /// Changes with every choice, so that an earlier one does nothing.
    choice: Mutex<u64>,
}

#[tauri::command]
pub fn sleep_after(app: AppHandle, timer: State<SleepTimer>, minutes: Option<u32>) {
    let choice = {
        let mut choice = timer.choice.lock().unwrap_or_else(PoisonError::into_inner);
        *choice += 1;
        *choice
    };
    let Some(minutes) = minutes else { return };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(u64::from(minutes) * 60));
        let timer = app.state::<SleepTimer>();
        let current = *timer.choice.lock().unwrap_or_else(PoisonError::into_inner);
        let player = app.state::<Player>();
        if current == choice && player.snapshot().status == PlayerStatus::Playing {
            player.pause();
        }
    });
}
