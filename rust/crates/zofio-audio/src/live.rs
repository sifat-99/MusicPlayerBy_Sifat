//! Radio stations.
//!
//! Nobody knows when the next piece of a broadcast arrives, and the engine must never wait for
//! it. So a thread of its own connects, decodes and connects again after an interruption, and
//! [`LiveReader`] takes what is there, or silence.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use symphonia::core::formats::probe::Hint;
use symphonia::core::io::ReadOnlySource;
use zofio_core::ipc::OnAir;

use crate::resampler::Resampler;
use crate::{CHANNELS, OpenError, TrackReader};

/// Every broadcast is converted to this, because the next connection may bring another rate.
pub(crate) const RATE: u32 = 48_000;
const BLOCK: usize = 1024 * CHANNELS;
/// Sound to collect before it is heard, so that a short delay on the way goes unnoticed.
const START: usize = samples(1_500);
/// The thread does not decode further ahead than this.
const MOST: usize = samples(10_000);
/// How long to wait before connecting again. After the last of these the station is given up.
const PAUSES: [Duration; 6] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
    Duration::from_secs(10),
    Duration::from_secs(15),
];
/// A station that was never heard is given up sooner: most likely it is gone.
const FIRST_PAUSES: usize = 2;
/// A connection that lasted this long was a good one.
const GOOD_AFTER: Duration = Duration::from_secs(10);

const fn samples(millis: usize) -> usize {
    RATE as usize / 1000 * millis * CHANNELS
}

/// The sound of a station, as it arrives.
pub struct Broadcast {
    pub sound: Box<dyn Read + Send + Sync>,
    /// The sound's MIME type, if the station tells.
    pub mime: Option<String>,
    /// What plays, if the station tells. Whoever reads `sound` keeps this up to date.
    pub title: Arc<Mutex<Option<String>>>,
}

/// Connects to the station at this address, or says why not. It may take its time, but reading
/// must fail when nothing arrives for a while.
pub type OpenStation = Arc<dyn Fn(&str) -> Result<Broadcast, String> + Send + Sync>;

#[derive(Default)]
struct State {
    sound: VecDeque<f32>,
    title: Arc<Mutex<Option<String>>>,
    is_waiting: bool,
    /// Nobody listens any more.
    is_closed: bool,
    failure: Option<String>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Some sound was taken, or nobody listens any more.
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for this time. Returns `false` when nobody listens any more.
    fn rest(&self, time: Duration) -> bool {
        let wait = self
            .changed
            .wait_timeout_while(self.lock(), time, |state| !state.is_closed);
        !wait.unwrap_or_else(PoisonError::into_inner).0.is_closed
    }

    /// Waits until there is room. Returns `false` when nobody listens any more.
    fn push(&self, sound: &[f32]) -> bool {
        let wait = self.changed.wait_while(self.lock(), |state| {
            !state.is_closed && state.sound.len() >= MOST
        });
        let mut state = wait.unwrap_or_else(PoisonError::into_inner);
        state.sound.extend(sound);
        !state.is_closed
    }
}

/// Tells what a station does while its [`LiveReader`] is used elsewhere.
pub(crate) struct Monitor(Arc<Shared>);

impl Monitor {
    pub fn now(&self) -> OnAir {
        let state = self.0.lock();
        let title = state.title.lock().unwrap_or_else(PoisonError::into_inner);
        OnAir {
            is_waiting: state.is_waiting,
            title: title.clone(),
        }
    }
}

/// The sound of a station, without an end. Dropping it ends the connection.
pub struct LiveReader(Arc<Shared>);

impl LiveReader {
    pub fn open(url: &str, open: OpenStation) -> Self {
        let shared = Arc::new(Shared::default());
        shared.lock().is_waiting = true;
        let (url, theirs) = (url.to_owned(), Arc::clone(&shared));
        std::thread::spawn(move || listen(&url, &open, &theirs));
        Self(shared)
    }

    pub(crate) fn monitor(&self) -> Monitor {
        Monitor(Arc::clone(&self.0))
    }

    /// Appends sound, or silence while there is none. Fails once the station is given up.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, OpenError> {
        let mut state = self.0.lock();
        let has_failed = state.failure.is_some();
        if state.sound.is_empty()
            && let Some(reason) = state.failure.take()
        {
            return Err(OpenError::Station(reason));
        }
        if state.sound.is_empty() {
            state.is_waiting = true;
        } else if state.sound.len() >= START || has_failed {
            state.is_waiting = false;
        }
        if state.is_waiting {
            out.resize(out.len() + BLOCK, 0.0);
            return Ok(true);
        }
        let count = BLOCK.min(state.sound.len());
        out.extend(state.sound.drain(..count));
        drop(state);
        self.0.changed.notify_all();
        Ok(true)
    }
}

impl Drop for LiveReader {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.changed.notify_all();
    }
}

/// Connects again and again, until nobody listens or nothing helps.
fn listen(url: &str, open: &OpenStation, shared: &Shared) {
    let mut was_heard = false;
    let mut tries = 0;
    loop {
        let most = if was_heard {
            PAUSES.len()
        } else {
            FIRST_PAUSES
        };
        if !shared.rest(PAUSES[tries]) {
            return;
        }
        let mut heard_since = None;
        let reason = match receive(url, open, shared, &mut heard_since) {
            Ok(()) => return,
            Err(reason) => reason,
        };
        if heard_since.is_some_and(|time| time.elapsed() >= GOOD_AFTER) {
            was_heard = true;
            tries = 0;
        }
        tries += 1;
        if tries >= most {
            shared.lock().failure = Some(reason);
            return;
        }
    }
}

/// Decodes one connection. Returns when nobody listens, or why it ended.
fn receive(
    url: &str,
    open: &OpenStation,
    shared: &Shared,
    heard_since: &mut Option<Instant>,
) -> Result<(), String> {
    let Broadcast { sound, mime, title } = open(url)?;
    shared.lock().title = title;
    let mut hint = Hint::new();
    if let Some(mime) = &mime {
        hint.mime_type(mime);
    }
    let source = Box::new(ReadOnlySource::new(sound));
    let mut reader = TrackReader::decode(source, &hint, None).map_err(|e| e.to_string())?;
    let mut resampler = match reader.sample_rate() {
        RATE => None,
        other => Some(Resampler::new(other, RATE)?),
    };
    let (mut decoded, mut ready) = (Vec::new(), Vec::new());
    loop {
        decoded.clear();
        match reader.read(&mut decoded) {
            Ok(true) => {}
            Ok(false) => return Err("the station stopped sending".to_owned()),
            Err(error) => return Err(error.to_string()),
        }
        heard_since.get_or_insert_with(Instant::now);
        let sound = match &mut resampler {
            Some(resampler) => {
                ready.clear();
                resampler.push(&decoded, &mut ready);
                &ready
            }
            None => &decoded,
        };
        if !shared.push(sound) {
            return Ok(());
        }
    }
}
