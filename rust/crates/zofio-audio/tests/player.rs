//! Runs the whole player against a fake sound device that records what would be heard.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{LEFT_HZ, LEN, RATE, fixture, strength, worst_error, write_wav};
use zofio_audio::output::{Feed, OutputDevice};
use zofio_audio::{Broadcast, Event, OpenStation, Player, Snapshot, Status};
use zofio_core::{Repeat, Session, Source, Track};

const PATIENCE: Duration = Duration::from_secs(5);
/// Fades last 256 frames.
const FADE: usize = 300;

#[derive(Clone, Default)]
struct Speaker {
    feed: Arc<Mutex<Option<Feed>>>,
    opened: Arc<AtomicUsize>,
    unplugged: Arc<AtomicBool>,
    broken: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
}

struct FakeDevice(Speaker);

impl OutputDevice for FakeDevice {
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn set_active(&mut self, active: bool) {
        self.0.active.store(active, Ordering::SeqCst);
    }
    fn has_failed(&self) -> bool {
        self.0.broken.load(Ordering::SeqCst)
    }
}

struct Rig {
    player: Player,
    events: Receiver<Event>,
    speaker: Speaker,
}

impl Rig {
    fn new() -> Self {
        Self::with_stations(Arc::new(|_| Err("no radio here".to_owned())))
    }

    fn with_stations(open_station: OpenStation) -> Self {
        let speaker = Speaker::default();
        let handle = speaker.clone();
        let (player, events) = Player::with(
            Box::new(move |feed| {
                if handle.unplugged.load(Ordering::SeqCst) {
                    return Err("nothing plugged in".to_owned());
                }
                *handle.feed.lock().unwrap() = Some(feed);
                handle.opened.fetch_add(1, Ordering::SeqCst);
                handle.broken.store(false, Ordering::SeqCst);
                Ok(Box::new(FakeDevice(handle.clone())) as Box<dyn OutputDevice>)
            }),
            open_station,
        );
        Self {
            player,
            events,
            speaker,
        }
    }

    fn playing(tracks: &[Track]) -> Self {
        let rig = Self::new();
        rig.player.play(tracks.to_vec(), 0);
        rig.wait("playing", |now| now.status == Status::Playing);
        rig
    }

    fn wait(&self, what: &str, condition: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let start = Instant::now();
        loop {
            let snapshot = self.player.snapshot();
            if condition(&snapshot) {
                return snapshot;
            }
            assert!(
                start.elapsed() < PATIENCE,
                "waited for {what}: {snapshot:?}"
            );
            sleep(Duration::from_millis(2));
        }
    }

    fn wait_event(&self, condition: impl Fn(&Event) -> bool) -> Event {
        let start = Instant::now();
        while let Ok(event) = self.events.recv_timeout(PATIENCE - start.elapsed()) {
            if condition(&event) {
                return event;
            }
        }
        panic!("the event never came");
    }

    /// Plays `frames` through the speaker, waiting for the engine whenever it falls behind.
    fn hear(&self, frames: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        while heard.len() < frames * 2 {
            let count = (frames - heard.len() / 2).min(512);
            let start = Instant::now();
            while self.ready() < count && start.elapsed() < Duration::from_millis(400) {
                sleep(Duration::from_millis(1));
            }
            let mut block = vec![0.0; count * 2];
            self.speaker
                .feed
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .fill(&mut block);
            heard.extend(block);
        }
        heard
    }

    fn ready(&self) -> usize {
        let feed = self.speaker.feed.lock().unwrap();
        feed.as_ref().map_or(0, Feed::available_frames)
    }

    /// Fades out and drops audio from before a jump, then waits for the new audio.
    fn drop_old_audio(&self) {
        self.hear(FADE);
        self.settle();
    }

    /// Lets the engine handle everything sent so far.
    fn settle(&self) {
        sleep(Duration::from_millis(60));
    }
}

fn song(name: &str) -> Track {
    at(&fixture(name))
}

fn at(path: &Path) -> Track {
    let path = path.to_str().unwrap().to_owned();
    Track::new(Source::File { path: path.clone() }, path)
}

fn both() -> [Track; 2] {
    [song("a.flac"), song("b.flac")]
}

/// Checks that `heard` is the test tone from `first` on, ignoring the fade at the start.
fn assert_tone(heard: &[f32], first: usize) {
    let error = worst_error(&heard[FADE * 2..], RATE, first + FADE);
    assert!(error < 0.001, "off by {error}");
}

fn near(position: Duration, secs: f64) -> bool {
    (position.as_secs_f64() - secs).abs() < 0.001
}

fn frames(secs: f64) -> usize {
    (secs * f64::from(RATE)).round() as usize
}

#[test]
fn a_queue_plays_through_without_a_break() {
    let rig = Rig::playing(&both());
    assert_tone(&rig.hear(2 * LEN), 0);
    rig.wait_event(|event| *event == Event::QueueEnded);
    let end = rig.wait("the end", |now| now.status == Status::Paused);
    assert_eq!((end.index, end.position), (Some(1), Duration::ZERO));

    rig.player.resume();
    rig.wait("playing", |now| now.status == Status::Playing);
    assert_tone(&rig.hear(frames(0.5)), LEN);
}

#[test]
fn the_screen_follows_what_is_heard_not_what_is_buffered() {
    let rig = Rig::playing(&both());
    rig.hear(frames(1.45));
    let now = rig.wait("1.45 s", |now| near(now.position, 1.45));
    assert_eq!(now.index, Some(0));
    assert_eq!(now.duration, Some(Duration::from_millis(1500)));
    rig.hear(frames(0.15));
    let now = rig.wait("the next track", |now| near(now.position, 0.1));
    assert_eq!(now.index, Some(1));
}

#[test]
fn pausing_and_seeking() {
    let rig = Rig::playing(&both());
    rig.hear(frames(0.5));
    rig.player.pause();
    rig.wait("paused", |now| now.status == Status::Paused);
    let fade = rig.hear(2000);
    assert!(fade[FADE * 2..].iter().all(|&sample| sample == 0.0));
    let start = Instant::now();
    while rig.speaker.active.load(Ordering::SeqCst) {
        assert!(start.elapsed() < PATIENCE, "the device was left running");
        sleep(Duration::from_millis(5));
    }

    rig.player.seek(Duration::from_secs_f64(1.0));
    rig.wait("the seek", |now| now.position == Duration::from_secs(1));
    rig.player.resume();
    rig.wait("playing", |now| now.status == Status::Playing);
    assert!(rig.speaker.active.load(Ordering::SeqCst));
    rig.drop_old_audio();
    let from = rig.player.snapshot().position.as_secs_f64();
    assert!(from < 1.01, "{from}");
    assert_tone(&rig.hear(LEN), frames(from));
}

#[test]
fn moving_through_the_queue() {
    let rig = Rig::playing(&[both(), both()].concat());
    rig.player.next();
    rig.wait("track 1", |now| now.index == Some(1));
    rig.player.jump_to(3);
    rig.wait("track 3", |now| now.index == Some(3));
    rig.player.previous();
    let now = rig.wait("track 2", |now| now.index == Some(2));
    assert_eq!(
        (now.status, now.position),
        (Status::Playing, Duration::ZERO)
    );
    rig.player.stop();
    let now = rig.wait("stopped", |now| now.status == Status::Stopped);
    assert_eq!((now.track, now.index, now.duration), (None, None, None));
    assert!(rig.player.queue().is_empty());
    rig.player.play(Vec::new(), 0);
    rig.player.next();
    rig.player.seek(Duration::from_secs(1));
    rig.player.set_shuffle(true);
    rig.player.resume();
    rig.settle();
    assert_eq!(rig.player.snapshot().status, Status::Stopped);
}

#[test]
fn shuffle_keeps_the_song_going_even_when_the_next_one_was_ready() {
    let rig = Rig::playing(&vec![both(); 10].concat());
    let before = frames(1.4);
    rig.hear(before);
    rig.settle();
    rig.player.set_shuffle(true);
    let now = rig.wait("shuffle", |now| now.shuffle);
    assert_eq!(now.index, Some(0));
    assert!(near(now.position, 1.4), "{now:?}");

    let queue = rig.player.queue();
    assert_eq!((now.place, queue.len()), (0, 20));

    let mut visited = vec![0];
    for _ in 0..19 {
        rig.player.next();
        let last = visited.last().copied();
        visited.push(rig.wait("next", |now| now.index != last).index.unwrap());
    }
    let order: Vec<usize> = queue.iter().map(|entry| entry.index).collect();
    assert_eq!(visited, order);
    visited.sort_unstable();
    assert_eq!(visited, (0..20).collect::<Vec<_>>());
}

#[test]
fn a_closed_app_goes_on_where_it_was() {
    let before = Rig::playing(&both());
    assert_eq!(Rig::new().player.session(), None);
    before.player.next();
    before.wait("next", |now| now.place == 1);
    before.player.seek(Duration::from_millis(700));
    before.player.set_repeat(Repeat::All);
    before.player.set_speed(1.5);
    before.wait("everything", |now| {
        now.speed == 1.5 && now.repeat == Repeat::All && near(now.position, 0.7)
    });
    let session = before.player.session().expect("something plays");
    assert_eq!(session.position_ms, 700);

    let rig = Rig::new();
    rig.player.restore(Session {
        speed: 1.0,
        ..session
    });
    let now = rig.wait("the same place", |now| now.status == Status::Paused);
    assert_eq!((now.place, now.repeat), (1, Repeat::All));
    assert_eq!(now.track, Some(song("b.flac")));
    assert!(near(now.position, 0.7) && now.duration.is_some(), "{now:?}");
    assert_eq!(rig.speaker.opened.load(Ordering::SeqCst), 0, "silent");
    rig.player.resume();
    rig.wait("playing", |now| now.status == Status::Playing);
    let b = frames(rig.player.snapshot().duration.unwrap().as_secs_f64());
    assert_tone(&rig.hear(frames(0.3)), b + frames(0.7));
}

#[test]
fn a_song_can_repeat_without_a_break() {
    let rig = Rig::playing(&[song("a.flac")]);
    let length = frames(rig.player.snapshot().duration.unwrap().as_secs_f64());
    rig.player.set_repeat(Repeat::One);
    rig.wait("repeat", |now| now.repeat == Repeat::One);
    let heard = rig.hear(3 * length);
    for round in 1..3 {
        let begin = round * length * 2;
        assert!(worst_error(&heard[begin..begin + 2 * length], RATE, 0) < 0.001);
    }
    assert_eq!(rig.player.snapshot().status, Status::Playing);
}

#[test]
fn a_song_can_be_put_before_one_that_was_ready() {
    let rig = Rig::playing(&both());
    let length = frames(rig.player.snapshot().duration.unwrap().as_secs_f64());
    rig.hear(length - frames(0.1));
    rig.settle();
    rig.player.enqueue(vec![song("a.flac")], true);
    rig.player.enqueue(vec![song("a.flac")], false);
    rig.wait("four songs", |_| rig.player.queue_length() == 4);
    rig.hear(frames(0.2));
    let now = rig.wait("the new song", |now| now.place == 1);
    assert_eq!(now.track, Some(song("a.flac")));
    // The song that plays stays, others go.
    for index in [1, 0] {
        rig.player.remove(index);
    }
    rig.wait("one less", |now| now.place == 0);
    assert_eq!(rig.player.queue_length(), 3);

    let empty = Rig::new();
    empty.player.enqueue(vec![song("b.flac")], false);
    empty.wait("playing", |now| now.status == Status::Playing);
}

#[test]
fn repeating_ends_when_nothing_can_be_played() {
    let folder = tempfile::tempdir().unwrap();
    let broken = folder.path().join("broken.mp3");
    std::fs::write(&broken, "not music").unwrap();
    let rig = Rig::new();
    rig.player.set_repeat(Repeat::All);
    rig.player.play(vec![at(&broken), at(&broken)], 0);
    rig.wait_event(|event| matches!(event, Event::TrackFailed { .. }));
    rig.wait("the end", |now| {
        now.status == Status::Stopped && now.queue_revision > 1
    });
}

#[test]
fn unplayable_tracks_are_skipped() {
    let folder = tempfile::tempdir().unwrap();
    let broken = folder.path().join("broken.mp3");
    std::fs::write(&broken, "not music").unwrap();
    let online = Track::new(
        Source::Online {
            video_id: "x".into(),
        },
        "online",
    );
    let [a, b] = both();
    let missing = at(&folder.path().join("missing.flac"));
    let queue = [
        at(&broken),
        a,
        missing.clone(),
        online.clone(),
        b,
        at(&broken),
    ];

    let rig = Rig::playing(&queue);
    assert_eq!(rig.wait("a", |now| now.index.is_some()).index, Some(1));
    assert_tone(&rig.hear(LEN + frames(1.0)), 0);
    let now = rig.wait("1.0 s", |now| near(now.position, 1.0));
    assert_eq!(now.index, Some(4));
    rig.hear(frames(0.5));
    let mut failed = Vec::new();
    while let Ok(event) = rig.events.recv_timeout(PATIENCE) {
        match event {
            Event::TrackFailed { track, .. } => failed.push(track.title),
            Event::QueueEnded => break,
            _ => {}
        }
    }
    let names = [&queue[0], &missing, &online, &queue[5]].map(|track| track.title.clone());
    assert_eq!(failed, names);

    rig.player.play(vec![at(&broken), missing, online], 0);
    rig.wait("giving up", |now| now.status == Status::Stopped);
}

#[test]
fn going_back_skips_unplayable_tracks_backwards() {
    let folder = tempfile::tempdir().unwrap();
    let missing = at(&folder.path().join("missing.flac"));
    let [a, b] = both();
    let rig = Rig::playing(&[missing.clone(), a, missing, b]);
    rig.player.jump_to(3);
    rig.wait("the last track", |now| now.index == Some(3));
    rig.player.previous();
    rig.wait("the second track", |now| now.index == Some(1));
    // Nothing before it can be played, so it starts again.
    rig.player.previous();
    rig.settle();
    let now = rig.wait("the second track", |now| now.index == Some(1));
    assert_eq!(now.status, Status::Playing);
}

#[test]
fn a_track_that_breaks_off_is_reported() {
    let folder = tempfile::tempdir().unwrap();
    let cut = folder.path().join("cut.m4a");
    let data = std::fs::read(fixture("a.m4a")).unwrap();
    std::fs::write(&cut, &data[..data.len() / 2]).unwrap();
    let [a, b] = both();
    let rig = Rig::playing(&[a, at(&cut), b]);
    assert_tone(&rig.hear(2 * LEN), 0);
    let event = rig.wait_event(|event| matches!(event, Event::TrackFailed { .. }));
    assert!(matches!(event, Event::TrackFailed { track, .. } if *track == at(&cut)));
    rig.wait_event(|event| *event == Event::QueueEnded);
}

#[test]
fn speed_and_pitch_change_without_losing_the_place() {
    let rig = Rig::playing(&both());
    rig.hear(frames(0.5));
    rig.settle();
    rig.player.set_speed(2.0);
    let now = rig.wait("double speed", |now| now.speed == 2.0);
    assert!(near(now.position, 0.5), "{now:?}");
    rig.drop_old_audio();
    let from = rig.player.snapshot().position.as_secs_f64();
    assert!((0.5..0.52).contains(&from), "{from}");
    rig.hear(frames(0.25));
    rig.wait("half a second more", |now| near(now.position, from + 0.5));

    rig.player.set_pitch(1.2);
    rig.player.set_speed(9.0);
    let now = rig.wait("pitch", |now| now.pitch == 1.2);
    assert_eq!(now.speed, 2.0);
    rig.player.set_speed(1.0);
    rig.player.set_pitch(1.0);
    rig.wait("normal", |now| now.speed == 1.0 && now.pitch == 1.0);
    rig.player.set_speed(f64::NAN);
    rig.settle();
    assert_eq!(rig.player.snapshot().speed, 1.0);
}

#[test]
fn volume_scales_the_sound() {
    let rig = Rig::playing(&both());
    rig.player.set_volume(0.5);
    rig.wait("volume", |now| now.volume == 0.5);
    let heard: Vec<f32> = rig.hear(frames(0.5)).iter().map(|s| s * 2.0).collect();
    assert_tone(&heard, 0);
    rig.player.set_volume(0.0);
    rig.wait("mute", |now| now.volume == 0.0);
    assert!(rig.hear(2000)[FADE * 2..].iter().all(|&s| s == 0.0));
    rig.wait("time to pass", |now| {
        near(now.position, 0.5 + 2000.0 / 44_100.0)
    });
}

#[test]
fn losing_the_sound_device() {
    let rig = Rig::playing(&both());
    rig.hear(frames(0.5));
    rig.wait("0.5 s", |now| near(now.position, 0.5));

    // Replaced by another device: carries on from the same place.
    rig.speaker.broken.store(true, Ordering::SeqCst);
    let start = Instant::now();
    while rig.speaker.opened.load(Ordering::SeqCst) < 2 {
        assert!(start.elapsed() < PATIENCE);
        sleep(Duration::from_millis(2));
    }
    assert_tone(&rig.hear(frames(0.2)), frames(0.5));

    // No device left: pauses, keeps the place, and can resume later.
    rig.wait("0.7 s", |now| near(now.position, 0.7));
    rig.speaker.unplugged.store(true, Ordering::SeqCst);
    rig.speaker.broken.store(true, Ordering::SeqCst);
    rig.wait_event(|event| matches!(event, Event::OutputFailed { .. }));
    let now = rig.wait("paused", |now| now.status == Status::Paused);
    assert!(near(now.position, 0.7), "{now:?}");
    rig.speaker.unplugged.store(false, Ordering::SeqCst);
    rig.player.resume();
    rig.wait("playing", |now| now.status == Status::Playing);
    assert_tone(&rig.hear(frames(0.2)), frames(0.7));
}

// --- Radio ---

fn station(name: &str) -> Track {
    let url = format!("http://{name}.test/");
    Track::new(Source::Station { url }, name)
}

/// Stations that send the test tone for so many seconds, and then hang up. Also counts how
/// often somebody connects.
fn broadcasts(secs: f64) -> (OpenStation, Arc<AtomicUsize>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tone.wav");
    write_wav(&path, RATE, 0, frames(secs));
    let tone = std::fs::read(path).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let open = move |url: &str| {
        let call = counter.fetch_add(1, Ordering::SeqCst) + 1;
        if url.contains("gone") {
            return Err("nobody is there".to_owned());
        }
        Ok(Broadcast {
            sound: Box::new(std::io::Cursor::new(tone.clone())),
            mime: Some("audio/wav".to_owned()),
            title: Arc::new(Mutex::new(Some(format!("Song {call}")))),
        })
    };
    (Arc::new(open), calls)
}

/// Listens at twice the normal speed until something happens. Returns what was heard.
///
/// Broadcasts need the time that passes, and say what they do only while somebody listens.
fn listen(rig: &Rig, what: &str, done: impl Fn(&Snapshot, usize) -> bool) -> Vec<f32> {
    let start = Instant::now();
    let mut heard = Vec::new();
    while !done(&rig.player.snapshot(), heard.len() / 2) {
        assert!(start.elapsed() < 2 * PATIENCE, "waited for {what}");
        let is_open = rig.speaker.feed.lock().unwrap().is_some();
        if is_open {
            heard.extend(rig.hear(frames(0.01)));
        }
        sleep(Duration::from_millis(5));
    }
    heard
}

fn is_heard(now: &Snapshot, _: usize) -> bool {
    now.on_air.as_ref().is_some_and(|air| !air.is_waiting)
}

#[test]
fn a_station_plays_until_it_is_paused_and_then_connects_again() {
    let (open, calls) = broadcasts(60.0);
    let rig = Rig::with_stations(open);
    rig.player.play(vec![station("one"), station("two")], 0);
    listen(&rig, "the sound", is_heard);
    let now = rig.player.snapshot();
    assert_eq!((now.status, now.duration), (Status::Playing, None));
    assert_eq!(now.on_air.unwrap().title.as_deref(), Some("Song 1"));
    // The first third of a second may still be silence from before the sound came.
    listen(&rig, "the silence to pass", |_, count| count >= frames(0.5));
    let heard = listen(&rig, "a second", |_, count| count >= frames(1.0));
    let loudness = strength(&heard, RATE, LEFT_HZ);
    assert!((loudness - 0.3).abs() < 0.01, "{loudness}");
    assert!(rig.player.snapshot().position > Duration::from_secs(1));

    // Neither seeking nor speed makes sense here.
    rig.player.seek(Duration::from_secs(20));
    rig.player.set_speed(2.0);
    rig.settle();
    let now = rig.player.snapshot();
    assert!(now.position < Duration::from_secs(5), "{now:?}");
    assert_eq!((now.speed, calls.load(Ordering::SeqCst)), (1.0, 1));

    rig.player.pause();
    let now = rig.wait("paused", |now| now.status == Status::Paused);
    assert_eq!(now.on_air.unwrap().title, None);
    rig.hear(FADE);
    assert!(rig.hear(4000).iter().all(|&sample| sample == 0.0));
    rig.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    rig.player.resume();
    rig.wait("playing", |now| now.status == Status::Playing);
    listen(&rig, "the sound again", is_heard);
    let now = rig.player.snapshot();
    assert_eq!(now.on_air.unwrap().title.as_deref(), Some("Song 2"));

    rig.player.next();
    let now = rig.wait("the next station", |now| now.index == Some(1));
    assert_eq!(now.status, Status::Playing);
    // The user's own songs go on at the speed that was chosen for them.
    rig.player.play(both().to_vec(), 0);
    let now = rig.wait("a song", |now| {
        now.on_air.is_none() && now.duration.is_some()
    });
    assert_eq!(now.speed, 2.0);
}

#[test]
fn a_station_that_hangs_up_is_called_again_before_anybody_notices() {
    let (open, calls) = broadcasts(3.0);
    let rig = Rig::with_stations(open);
    rig.player.play(vec![station("one")], 0);
    listen(&rig, "the sound", is_heard);
    listen(&rig, "the silence to pass", |_, count| count >= frames(0.5));
    let heard = listen(&rig, "both calls", |_, count| count >= frames(4.0));
    // The second call does not begin where the first one broke off, but there is no silence.
    let is_loud = |part: &[f32]| part.iter().any(|sample| sample.abs() > 0.1);
    assert!(heard.chunks(2 * frames(0.01)).all(is_loud));
    let now = rig.player.snapshot();
    assert_eq!(
        (now.status, calls.load(Ordering::SeqCst)),
        (Status::Playing, 2)
    );
}

#[test]
fn a_station_that_is_gone_is_reported_and_stays_chosen() {
    let (open, calls) = broadcasts(3.0);
    let rig = Rig::with_stations(open);
    rig.player.play(vec![station("gone"), station("two")], 0);
    rig.wait("playing", |now| now.status == Status::Playing);
    let has_ended = |now: &Snapshot, _| now.status != Status::Playing;
    let silence = listen(&rig, "the station to be given up", has_ended);
    assert!(silence.iter().all(|&sample| sample == 0.0));
    let event = rig.wait_event(|event| matches!(event, Event::TrackFailed { .. }));
    let Event::TrackFailed { track, reason } = event else {
        unreachable!()
    };
    assert_eq!(track.title, "gone");
    assert!(reason.contains("nobody is there"), "{reason}");
    let now = rig.player.snapshot();
    assert_eq!((now.status, now.index), (Status::Paused, Some(0)));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_station_from_last_time_waits_for_the_user() {
    let (open, calls) = broadcasts(30.0);
    let rig = Rig::with_stations(open);
    let mut queue = zofio_core::Queue::default();
    queue.play(vec![station("one")], 0, 1);
    rig.player.restore(Session {
        queue,
        position_ms: 9000,
        duration_ms: None,
        speed: 1.0,
        pitch: 1.0,
    });
    rig.wait("the station", |now| now.status == Status::Paused);
    rig.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    rig.player.resume();
    let now = rig.wait("playing", |now| now.status == Status::Playing);
    assert_eq!(now.position, Duration::ZERO);
    rig.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
