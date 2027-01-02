use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use zofio_core::ipc::PlayerStatus as Status;
use zofio_core::ipc::{OnAir, QueueEntry};
use zofio_core::{Queue, Repeat, Session, Source, Track, TrackKey};

use crate::live::Monitor;
use crate::output::{self, Feed, OutputDevice, Sink};
use crate::{CHANNELS, LiveReader, OpenError, OpenStation, Renderer, TrackReader};

/// How often the engine tops up the buffer while playing. The buffer lasts much longer.
const TICK: Duration = Duration::from_millis(20);
const IDLE_TICK: Duration = Duration::from_millis(500);
/// Room needed for one rendered block.
const BLOCK_ROOM: usize = 1024;
/// How long the device keeps running after a pause, so that the fade-out is heard.
const REST_AFTER: Duration = Duration::from_millis(300);
pub const MIN_EFFECT: f64 = 0.5;
pub const MAX_EFFECT: f64 = 2.0;

/// Everything a screen needs to draw the player.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub status: Status,
    pub track: Option<Track>,
    /// Place of `track` in the queue as it was given, whether or not shuffle is on.
    pub index: Option<usize>,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub speed: f64,
    pub pitch: f64,
    pub volume: f32,
    /// Changes whenever [`Player::queue`] does.
    pub queue_revision: u64,
    /// Place of `track` in [`Player::queue`].
    pub place: usize,
    /// Only while `track` is a radio station.
    pub on_air: Option<OnAir>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Something in [`Snapshot`] other than the position has changed.
    Changed,
    /// The last track has finished.
    QueueEnded,
    /// A track could not be played, or broke off part-way, and was skipped.
    TrackFailed { track: Box<Track>, reason: String },
    /// There is no working sound device. Playback is paused.
    OutputFailed { reason: String },
}

enum Command {
    Play(Vec<Track>, usize),
    Restore(Box<Session>),
    Enqueue(Vec<Track>, bool),
    Remove(usize),
    Resume,
    Pause,
    Next,
    Previous,
    JumpTo(usize),
    Seek(Duration),
    Shuffle(bool),
    Repeat(Repeat),
    Effects(Option<f64>, Option<f64>),
    Volume(f32),
    Stop,
    Quit,
}

type OpenOutput = Box<dyn FnMut(Feed) -> Result<Box<dyn OutputDevice>, String> + Send>;

/// Plays a queue of tracks on a background thread. Every method returns immediately.
pub struct Player {
    commands: Sender<Command>,
    snapshot: Arc<Mutex<Snapshot>>,
    queue: Arc<Mutex<Queue>>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Uses the system's default sound device, which is opened when playback first starts.
    /// It plays files only.
    pub fn new() -> (Self, Receiver<Event>) {
        Self::with_output(Box::new(output::open_default))
    }

    /// Like [`Self::new`], but also plays radio stations.
    pub fn with_stations(open_station: OpenStation) -> (Self, Receiver<Event>) {
        Self::with(Box::new(output::open_default), open_station)
    }

    pub fn with_output(open_output: OpenOutput) -> (Self, Receiver<Event>) {
        let no_stations = |_: &str| Err("this player has no radio".to_owned());
        Self::with(open_output, Arc::new(no_stations))
    }

    pub fn with(open_output: OpenOutput, open_station: OpenStation) -> (Self, Receiver<Event>) {
        let (commands, inbox) = mpsc::channel();
        let (events, event_receiver) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(Snapshot {
            status: Status::Stopped,
            track: None,
            index: None,
            position: Duration::ZERO,
            duration: None,
            shuffle: false,
            repeat: Repeat::Off,
            speed: 1.0,
            pitch: 1.0,
            volume: 1.0,
            queue_revision: 0,
            place: 0,
            on_air: None,
        }));
        let queue = Arc::new(Mutex::new(Queue::default()));
        let shared = (Arc::clone(&snapshot), Arc::clone(&queue));
        // The engine is made on its own thread because sound devices may not change threads.
        let thread = std::thread::spawn(move || {
            Engine::new(open_output, open_station, events, shared).run(&inbox);
        });
        let player = Self {
            commands,
            snapshot,
            queue,
            thread: Some(thread),
        };
        (player, event_receiver)
    }

    pub fn snapshot(&self) -> Snapshot {
        lock(&self.snapshot).clone()
    }

    /// The queue in the order it plays.
    pub fn queue(&self) -> Vec<QueueEntry> {
        lock(&self.queue)
            .play_order()
            .map(|(index, track)| QueueEntry {
                index,
                track: track.clone(),
            })
            .collect()
    }

    pub fn queue_length(&self) -> usize {
        lock(&self.queue).tracks().len()
    }

    /// Everything that [`Self::restore`] needs. `None` while nothing is loaded.
    pub fn session(&self) -> Option<Session> {
        let now = self.snapshot();
        now.track?;
        let mut queue = lock(&self.queue).clone();
        queue.set_place(now.place);
        Some(Session {
            queue,
            position_ms: now.position.as_millis() as u64,
            duration_ms: now.duration.map(|duration| duration.as_millis() as u64),
            speed: now.speed,
            pitch: now.pitch,
        })
    }

    /// Loads what [`Self::session`] returned, paused. The sound device stays closed until
    /// playback goes on.
    pub fn restore(&self, session: Session) {
        self.send(Command::Restore(Box::new(session)));
    }

    /// Adds tracks after the current one, or at the end. Plays them if nothing is loaded.
    pub fn enqueue(&self, tracks: Vec<Track>, is_next: bool) {
        self.send(Command::Enqueue(tracks, is_next));
    }

    /// Takes the track at `index` out of the queue, unless it is the current one.
    pub fn remove(&self, index: usize) {
        self.send(Command::Remove(index));
    }

    /// Replaces the queue and plays `tracks[start]`. Does nothing if that does not exist.
    pub fn play(&self, tracks: Vec<Track>, start: usize) {
        self.send(Command::Play(tracks, start));
    }

    pub fn resume(&self) {
        self.send(Command::Resume);
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn next(&self) {
        self.send(Command::Next);
    }

    pub fn previous(&self) {
        self.send(Command::Previous);
    }

    /// Plays the track at `index` in the queue.
    pub fn jump_to(&self, index: usize) {
        self.send(Command::JumpTo(index));
    }

    pub fn seek(&self, position: Duration) {
        self.send(Command::Seek(position));
    }

    pub fn set_shuffle(&self, shuffle: bool) {
        self.send(Command::Shuffle(shuffle));
    }

    pub fn set_repeat(&self, repeat: Repeat) {
        self.send(Command::Repeat(repeat));
    }

    /// 1.0 is normal. Limited to 0.5 to 2.0.
    pub fn set_speed(&self, speed: f64) {
        self.send(Command::Effects(Some(speed), None));
    }

    /// 1.0 is normal. Limited to 0.5 to 2.0.
    pub fn set_pitch(&self, pitch: f64) {
        self.send(Command::Effects(None, Some(pitch)));
    }

    /// From 0.0 to 1.0.
    pub fn set_volume(&self, volume: f32) {
        self.send(Command::Volume(volume));
    }

    /// Stops and empties the queue.
    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    /// Ends the background thread, after which the event channel closes and every other
    /// method does nothing. Dropping the player does the same.
    pub fn shut_down(&self) {
        self.send(Command::Quit);
    }

    fn send(&self, command: Command) {
        // Fails only if the engine thread has ended, and then there is nothing to control.
        let _ = self.commands.send(command);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shut_down();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Output {
    device: Box<dyn OutputDevice>,
    sink: Sink,
}

/// What is heard from output frame `frame` onwards.
struct Mark {
    frame: u64,
    steps: usize,
    secs: f64,
    secs_per_frame: f64,
}

struct Engine {
    queue: Queue,
    status: Status,
    duration: Option<Duration>,
    speed: f64,
    pitch: f64,
    volume: f32,
    open_output: OpenOutput,
    open_station: OpenStation,
    /// Only while a station plays.
    monitor: Option<Monitor>,
    output: Option<Output>,
    /// `None` when stopped, or when the whole queue has been rendered.
    renderer: Option<Renderer>,
    timeline: VecDeque<Mark>,
    /// Durations of the tracks already opened past the one being heard, in queue order.
    /// Tracks that failed to open are included, because the queue still has to pass them.
    prepared: VecDeque<Option<Duration>>,
    /// When to let the device rest after a pause.
    rest_at: Option<Instant>,
    block: Vec<f32>,
    events: Sender<Event>,
    snapshot: Arc<Mutex<Snapshot>>,
    shared_queue: Arc<Mutex<Queue>>,
    queue_revision: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Forward,
    Back,
}

impl Engine {
    fn new(
        open_output: OpenOutput,
        open_station: OpenStation,
        events: Sender<Event>,
        (snapshot, shared_queue): (Arc<Mutex<Snapshot>>, Arc<Mutex<Queue>>),
    ) -> Self {
        Self {
            queue: Queue::default(),
            status: Status::Stopped,
            duration: None,
            speed: 1.0,
            pitch: 1.0,
            volume: 1.0,
            open_output,
            open_station,
            monitor: None,
            output: None,
            renderer: None,
            timeline: VecDeque::new(),
            prepared: VecDeque::new(),
            rest_at: None,
            block: Vec::new(),
            events,
            snapshot,
            shared_queue,
            queue_revision: 0,
        }
    }

    fn run(mut self, inbox: &Receiver<Command>) {
        loop {
            let busy = self.status == Status::Playing || self.rest_at.is_some();
            let mut command = match inbox.recv_timeout(if busy { TICK } else { IDLE_TICK }) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            while let Some(next) = command {
                if matches!(next, Command::Quit) {
                    return;
                }
                self.follow_playback();
                self.handle(next);
                command = inbox.try_recv().ok();
            }
            self.recover_output();
            self.follow_playback();
            self.fill_buffer();
            self.rest_when_paused();
            self.publish();
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Play(tracks, start) => {
                if self.queue.play(tracks, start, random_seed()).is_some() {
                    self.share_queue();
                    self.status = Status::Playing;
                    self.load(0.0);
                }
            }
            Command::Restore(session) => {
                self.stop();
                self.queue = session.queue;
                self.share_queue();
                self.speed = limit(Some(session.speed), self.speed);
                self.pitch = limit(Some(session.pitch), self.pitch);
                if self.queue.current().is_some() {
                    self.status = Status::Paused;
                    self.duration = session.duration_ms.map(Duration::from_millis);
                    self.set_base(Duration::from_millis(session.position_ms).as_secs_f64());
                }
            }
            Command::Enqueue(tracks, _) if self.status == Status::Stopped => {
                self.handle(Command::Play(tracks, 0));
            }
            Command::Enqueue(tracks, true) => {
                self.change_queue(|queue| queue.insert_next(tracks));
            }
            Command::Enqueue(tracks, false) => {
                self.change_queue(|queue| queue.append(tracks, random_seed()));
            }
            Command::Remove(index) => self.change_queue(|queue| {
                queue.remove(index);
            }),
            Command::Resume if self.status == Status::Paused => {
                self.status = Status::Playing;
                if self.output.is_none() || self.has_station() {
                    self.load(self.position());
                }
                self.apply_status();
            }
            Command::Pause if self.status == Status::Playing => {
                self.status = Status::Paused;
                if self.has_station() {
                    // What it sends now would be old by the time playback goes on.
                    self.load_station();
                }
                self.apply_status();
            }
            Command::Resume | Command::Pause | Command::Quit => {}
            Command::Next => {
                if self.queue.advance().is_some() {
                    self.load(0.0);
                }
            }
            Command::Previous => {
                if self.queue.go_back().is_some() {
                    self.load_towards(Direction::Back, 0.0);
                }
            }
            Command::JumpTo(index) => {
                if self.queue.jump_to(index).is_some() {
                    self.status = Status::Playing;
                    self.load(0.0);
                }
            }
            Command::Seek(position) => {
                if self.status != Status::Stopped && !self.has_station() {
                    self.load(position.as_secs_f64());
                }
            }
            Command::Shuffle(shuffle) => {
                self.change_queue(|queue| queue.set_shuffle(shuffle, random_seed()));
            }
            Command::Repeat(repeat) => {
                self.change_queue(|queue| queue.set_repeat(repeat));
            }
            Command::Effects(speed, pitch) => {
                self.speed = limit(speed, self.speed);
                self.pitch = limit(pitch, self.pitch);
                let applied = self.has_station()
                    || self
                        .renderer
                        .as_mut()
                        .is_some_and(|renderer| renderer.set_effects(self.speed, self.pitch));
                if !applied && self.output.is_some() {
                    self.load(self.position());
                }
            }
            Command::Volume(volume) => {
                if volume.is_finite() {
                    self.volume = volume.clamp(0.0, 1.0);
                }
                if let Some(output) = &self.output {
                    output.sink.set_volume(self.volume);
                }
            }
            Command::Stop => self.stop(),
        }
    }

    /// Changes what comes after the current track. The next tracks may already be in the
    /// buffer, which must then be filled again.
    fn change_queue(&mut self, change: impl FnOnce(&mut Queue)) {
        let ready = self.prepared.len();
        let coming = |queue: &Queue| -> Vec<TrackKey> {
            queue.upcoming().take(ready).map(Track::key).collect()
        };
        let before = coming(&self.queue);
        change(&mut self.queue);
        self.share_queue();
        let has_ended = self.renderer.is_none() && self.output.is_some();
        let has_more = self.queue.upcoming().nth(ready).is_some();
        if coming(&self.queue) != before || (has_ended && has_more) {
            self.load(self.position());
        }
    }

    fn stop(&mut self) {
        self.queue.clear();
        self.share_queue();
        self.status = Status::Stopped;
        self.renderer = None;
        self.monitor = None;
        self.timeline.clear();
        self.prepared.clear();
        self.duration = None;
        self.rest_at = None;
        self.output = None;
    }

    fn share_queue(&mut self) {
        *lock(&self.shared_queue) = self.queue.clone();
        self.queue_revision += 1;
    }

    fn load(&mut self, secs: f64) {
        self.load_towards(Direction::Forward, secs);
    }

    /// Restarts rendering from the current track at `secs`, dropping what was buffered.
    /// Tracks that cannot be played are skipped in this direction.
    fn load_towards(&mut self, direction: Direction, secs: f64) {
        if self.has_station() {
            self.load_station();
            return;
        }
        self.monitor = None;
        self.renderer = None;
        self.prepared.clear();
        self.timeline.clear();
        if self.output.is_none() && !self.open_device() {
            let length = self.queue.current().and_then(|track| track.duration_ms);
            self.duration = length.map(Duration::from_millis);
            self.set_base(secs);
            return;
        }
        let (mut direction, mut secs) = (direction, secs);
        // A queue that repeats has no end, even if nothing in it can be played.
        let mut attempts = 2 * self.queue.tracks().len();
        while let Some(track) = self.queue.current().cloned().filter(|_| attempts > 0) {
            attempts -= 1;
            let opened = open_track(&track).and_then(|mut reader| {
                self.duration = duration_of(&track, &reader);
                if let Some(duration) = self.duration {
                    secs = secs.min(duration.as_secs_f64());
                }
                if secs > 0.0 {
                    reader.seek(secs)?;
                }
                let rate = self.device_rate();
                Renderer::new(rate, reader, secs, self.speed, self.pitch)
            });
            match opened {
                Ok(renderer) => {
                    self.renderer = Some(renderer);
                    self.set_base(secs);
                    self.apply_status();
                    return;
                }
                Err(error) => {
                    self.report_failure(track, &error);
                    secs = 0.0;
                    if direction == Direction::Back && self.queue.go_back().is_some() {
                        continue;
                    }
                    // Nothing before it plays either, so return to where the user was.
                    direction = Direction::Forward;
                    if self.queue.advance().is_none() {
                        break;
                    }
                }
            }
        }
        self.stop();
    }

    fn has_station(&self) -> bool {
        self.queue.current().is_some_and(Track::is_station)
    }

    /// The speed of what plays. Nobody can hear more of a broadcast than there is.
    fn current_speed(&self) -> f64 {
        if self.has_station() { 1.0 } else { self.speed }
    }

    /// Connects to the current station, or ends the connection unless it should play.
    fn load_station(&mut self) {
        self.renderer = None;
        self.monitor = None;
        self.prepared.clear();
        self.timeline.clear();
        self.duration = None;
        let wants_sound = self.status == Status::Playing;
        if wants_sound
            && (self.output.is_some() || self.open_device())
            && let Some(Track {
                source: Source::Station { url },
                ..
            }) = self.queue.current()
        {
            let reader = LiveReader::open(url, Arc::clone(&self.open_station));
            self.monitor = Some(reader.monitor());
            self.renderer = Renderer::new(self.device_rate(), reader, 0.0, 1.0, 1.0).ok();
        }
        self.set_base(0.0);
        self.apply_status();
    }

    fn set_base(&mut self, secs: f64) {
        let rate = f64::from(self.device_rate());
        let frame = self.output.as_ref().map_or(0, |output| {
            output.sink.discard();
            output.sink.written()
        });
        self.timeline.push_back(Mark {
            frame,
            steps: 0,
            secs,
            secs_per_frame: self.current_speed() / rate,
        });
    }

    fn open_device(&mut self) -> bool {
        let (sink, feed) = output::channel(self.volume);
        match (self.open_output)(feed) {
            Ok(device) => {
                self.output = Some(Output { device, sink });
                true
            }
            Err(reason) => {
                if self.status == Status::Playing {
                    self.status = Status::Paused;
                }
                self.send(Event::OutputFailed { reason });
                false
            }
        }
    }

    fn device_rate(&self) -> u32 {
        self.output
            .as_ref()
            .map_or(48_000, |output| output.device.sample_rate().max(1))
    }

    fn recover_output(&mut self) {
        if self
            .output
            .as_ref()
            .is_some_and(|output| output.device.has_failed())
        {
            let position = self.position();
            self.output = None;
            self.load(position);
        }
    }

    fn apply_status(&mut self) {
        let playing = self.status == Status::Playing;
        if let Some(output) = &mut self.output {
            output.sink.set_playing(playing);
            if playing {
                output.device.set_active(true);
            }
        }
        self.rest_at = (!playing).then(|| Instant::now() + REST_AFTER);
    }

    fn rest_when_paused(&mut self) {
        if self.rest_at.is_some_and(|time| Instant::now() >= time) {
            self.rest_at = None;
            if let Some(output) = &mut self.output {
                output.device.set_active(false);
            }
        }
    }

    /// Seconds into the current track.
    fn position(&self) -> f64 {
        let Some(mark) = self.timeline.front() else {
            return 0.0;
        };
        let heard = self
            .output
            .as_ref()
            .map_or(mark.frame, |output| output.sink.heard());
        mark.secs + heard.saturating_sub(mark.frame) as f64 * mark.secs_per_frame
    }

    /// Moves the queue forward when a new track is heard, and notices the end.
    fn follow_playback(&mut self) {
        let Some(output) = &self.output else { return };
        let (heard, written) = (output.sink.heard(), output.sink.written());
        while self.timeline.get(1).is_some_and(|mark| mark.frame <= heard) {
            self.timeline.pop_front();
            let steps = self
                .timeline
                .front_mut()
                .map_or(0, |mark| std::mem::take(&mut mark.steps));
            for _ in 0..steps {
                self.queue.follow();
                self.duration = self.prepared.pop_front().flatten();
            }
        }
        let ended = self.renderer.is_none() && !self.timeline.is_empty() && heard >= written;
        if ended && self.status == Status::Playing {
            // Rest at the start of the last track, so that Play repeats it.
            self.status = Status::Paused;
            self.load(0.0);
            self.send(Event::QueueEnded);
        }
    }

    fn fill_buffer(&mut self) {
        while let Some(renderer) = &mut self.renderer {
            let Some(output) = &mut self.output else {
                return;
            };
            if output.sink.free_frames() < BLOCK_ROOM {
                return;
            }
            self.block.clear();
            let queue = &self.queue;
            let prepared = &mut self.prepared;
            let mut failures: Vec<(Track, OpenError)> = Vec::new();
            let mut next = |error: Option<OpenError>| {
                if let Some(error) = error {
                    let broken = match prepared.len() {
                        0 => queue.current(),
                        ahead => queue.upcoming().nth(ahead - 1),
                    };
                    failures.extend(broken.cloned().map(|track| (track, error)));
                }
                if queue.current().is_some_and(Track::is_station) {
                    // The user has chosen this one. Another would be a surprise.
                    return None;
                }
                for (steps, track) in (1..).zip(queue.upcoming().skip(prepared.len())) {
                    match open_track(track) {
                        Ok(reader) => {
                            prepared.push_back(duration_of(track, &reader));
                            return Some((steps, reader.into()));
                        }
                        Err(error) => {
                            prepared.push_back(None);
                            failures.push((track.clone(), error));
                        }
                    }
                }
                None
            };
            let points = renderer.render(&mut self.block, &mut next);
            let start = output.sink.written();
            let rate = f64::from(output.device.sample_rate().max(1));
            self.timeline.extend(points.iter().map(|point| Mark {
                frame: start + point.frame as u64,
                steps: point.steps,
                secs: point.secs,
                secs_per_frame: point.speed / rate,
            }));
            debug_assert!(self.block.len() <= BLOCK_ROOM * CHANNELS);
            output.sink.write(&self.block);
            if self.block.is_empty() {
                self.renderer = None;
            }
            for (track, error) in failures {
                self.report_failure(track, &error);
            }
        }
    }

    fn report_failure(&self, track: Track, error: &OpenError) {
        self.send(Event::TrackFailed {
            track: Box::new(track),
            reason: error.to_string(),
        });
    }

    fn publish(&self) {
        let snapshot = Snapshot {
            status: self.status,
            track: self.queue.current().cloned(),
            index: self.queue.current_index(),
            position: Duration::from_secs_f64(self.position().max(0.0)),
            duration: self.duration,
            shuffle: self.queue.is_shuffled(),
            repeat: self.queue.repeat(),
            speed: self.current_speed(),
            pitch: self.pitch,
            volume: self.volume,
            queue_revision: self.queue_revision,
            place: self.queue.place(),
            on_air: self
                .has_station()
                .then(|| self.monitor.as_ref().map(Monitor::now).unwrap_or_default()),
        };
        let mut shared = lock(&self.snapshot);
        let changed = Snapshot {
            position: shared.position,
            ..snapshot.clone()
        } != *shared;
        *shared = snapshot;
        drop(shared);
        if changed {
            self.send(Event::Changed);
        }
    }

    fn send(&self, event: Event) {
        // Nobody has to listen.
        let _ = self.events.send(event);
    }
}

fn open_track(track: &Track) -> Result<TrackReader, OpenError> {
    let path: &Path = track
        .path()
        .ok_or_else(|| OpenError::Unsupported("it is not a file".to_owned()))?;
    TrackReader::open(path)
}

/// A speed or pitch that the player can do. `current` stays if `value` makes no sense.
fn limit(value: Option<f64>, current: f64) -> f64 {
    value
        .filter(|value| value.is_finite())
        .map_or(current, |value| value.clamp(MIN_EFFECT, MAX_EFFECT))
}

fn duration_of(track: &Track, reader: &TrackReader) -> Option<Duration> {
    reader
        .duration_secs()
        .map(Duration::from_secs_f64)
        .or(track.duration_ms.map(Duration::from_millis))
}

fn random_seed() -> u64 {
    RandomState::new().hash_one(())
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    // These values are replaced in one go, so they are valid even if a thread panicked.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
