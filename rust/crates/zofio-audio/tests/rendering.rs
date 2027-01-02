//! Checks decoded audio against the exact tone that the test files were made from.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use common::{LEFT_HZ, LEN, RATE, fixture, strength, worst_error, write_wav};
use zofio_audio::{Renderer, TimePoint, TrackReader};

/// Being one frame off changes the tone by up to 0.028, so these limits catch that.
const LOSSY: f32 = 0.02;
const LOSSLESS: f32 = 0.0001;

/// Two halves of the tone, and how closely they must match it.
struct Format {
    name: &'static str,
    files: [PathBuf; 2],
    rate: u32,
    limit: f32,
}

impl Format {
    /// Frames in each file, which lasts 1.5 seconds.
    fn len(&self) -> usize {
        self.rate as usize * 3 / 2
    }
}

fn formats() -> Vec<Format> {
    let folder = std::env::temp_dir().join(format!("zofio-audio-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let wav = [folder.join("a.wav"), folder.join("b.wav")];
    if !wav[1].exists() {
        // Written under another name first, because tests run at the same time.
        for (i, path) in wav.iter().enumerate() {
            let partial = folder.join(format!("{i}-{:?}", std::thread::current().id()));
            write_wav(&partial, RATE, i * LEN, LEN);
            std::fs::rename(partial, path).unwrap();
        }
    }
    let pair = |extension: &str| ["a", "b"].map(|name| fixture(&format!("{name}.{extension}")));
    [
        ("wav", wav, RATE, LOSSLESS),
        ("flac", pair("flac"), RATE, LOSSLESS),
        ("mp3", pair("mp3"), RATE, LOSSY),
        ("m4a", pair("m4a"), RATE, LOSSY),
        ("ogg", pair("ogg"), RATE, LOSSY),
        ("opus", pair("opus"), 48_000, LOSSY),
    ]
    .map(|(name, files, rate, limit)| Format {
        name,
        files,
        rate,
        limit,
    })
    .into()
}

fn read_all(reader: &mut TrackReader) -> Vec<f32> {
    let mut samples = Vec::new();
    while reader.read(&mut samples).unwrap() {}
    samples
}

fn open(path: &Path) -> TrackReader {
    TrackReader::open(path).unwrap()
}

/// Renders the files one after another, checking the time points along the way.
fn render(files: &[PathBuf], rate: u32, speed: f64, pitch: f64) -> (Vec<f32>, Vec<TimePoint>) {
    let mut renderer = Renderer::new(rate, open(&files[0]), 0.0, speed, pitch).unwrap();
    let mut rest = files[1..].iter();
    let (mut samples, mut points) = (Vec::new(), Vec::new());
    loop {
        let start = samples.len() / 2;
        let block = renderer.render(&mut samples, &mut |_| Some((1, open(rest.next()?).into())));
        if samples.len() / 2 == start {
            return (samples, points);
        }
        points.extend(block.into_iter().map(|point| TimePoint {
            frame: point.frame + start,
            ..point
        }));
    }
}

#[test]
fn every_format_decodes_to_the_exact_length_and_sound() {
    for format in formats() {
        let (name, rate, len) = (format.name, format.rate, format.len());
        for (part, file) in format.files.iter().enumerate() {
            let mut reader = open(file);
            assert_eq!(reader.sample_rate(), rate, "{name}");
            assert_eq!(reader.duration_secs(), Some(1.5), "{name}");
            let samples = read_all(&mut reader);
            assert_eq!(samples.len() / 2, len, "{name} length");
            // The very edges of a lossy file are not exact.
            let middle = &samples[2000..samples.len() - 2000];
            let error = worst_error(middle, rate, part * len + 1000);
            assert!(error < format.limit, "{name} part {part}: off by {error}");
        }
    }
}

#[test]
fn apple_lossless_is_supported() {
    let samples = read_all(&mut open(&fixture("a.alac.m4a")));
    assert_eq!(samples.len() / 2, LEN);
    assert!(worst_error(&samples, RATE, 0) < LOSSLESS);
}

#[test]
fn an_opus_file_can_change_its_own_volume() {
    let full = read_all(&mut open(&fixture("a.opus")));
    let mut reader = open(&fixture("a.half-volume.opus"));
    for secs in [0.0, 0.75] {
        reader.seek(secs).unwrap();
        let half = read_all(&mut reader);
        let full = &full[full.len() - half.len()..];
        let difference = half.iter().zip(full).map(|(a, b)| (a * 2.0 - b).abs());
        assert!(difference.fold(0.0, f32::max) < 0.001, "from {secs}");
    }
}

#[test]
fn seeking_is_exact_in_every_format() {
    for format in formats() {
        let (name, rate, len) = (format.name, format.rate, format.len());
        let whole = read_all(&mut open(&format.files[0]));
        let mut reader = open(&format.files[0]);
        for secs in [0.0, 0.01, 0.5, 1.234, 0.3, 1.49] {
            reader.seek(secs).unwrap();
            let after = read_all(&mut reader);
            let skipped = (secs * f64::from(rate)).round() as usize;
            assert_eq!(after.len() / 2, len - skipped, "{name} from {secs}");
            let difference = after
                .iter()
                .zip(&whole[skipped * 2..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(
                difference < format.limit / 10.0,
                "{name} from {secs}: {difference}"
            );
        }
        for secs in [1.5, 99.0] {
            reader.seek(secs).unwrap();
            assert!(read_all(&mut reader).is_empty(), "{name} past the end");
        }
        reader.seek(1.0).unwrap();
        assert_eq!(
            read_all(&mut reader).len() / 2,
            len / 3,
            "{name} back again"
        );
    }
}

#[test]
fn tracks_join_without_a_gap() {
    for format in formats() {
        let name = format.name;
        for rate in [RATE, 48_000, 96_000] {
            let (samples, points) = render(&format.files, rate, 1.0, 1.0);
            assert_eq!(samples.len() / 2, 3 * rate as usize, "{name} at {rate}");

            let join = samples.len() / 4;
            let near = join - 3000..join + 3000;
            let error = worst_error(&samples[near.start * 2..near.end * 2], rate, near.start);
            // Lossy files are least exact at their edges, but a gap would measure 0.3.
            let limit = if format.limit == LOSSY { 0.15 } else { 0.001 };
            assert!(error < limit, "{name} at {rate}: {error} at the join");

            let next: Vec<_> = points.iter().filter(|point| point.steps > 0).collect();
            assert_eq!(next.len(), 1);
            assert_eq!(
                (next[0].frame, next[0].steps),
                (join, 1),
                "{name} at {rate}"
            );
            assert!(next[0].secs.abs() < 0.0001);
        }
    }
}

#[test]
fn tracks_with_different_rates_can_follow_each_other() {
    let folder = tempfile::tempdir().unwrap();
    let files = [44_100, 48_000, 22_050].map(|rate| {
        let path = folder.path().join(format!("{rate}.wav"));
        write_wav(&path, rate, 0, rate as usize);
        path
    });
    let (samples, points) = render(&files, 48_000, 1.0, 1.0);
    assert_eq!(samples.len() / 2, 3 * 48_000);
    for second in 0..3 {
        let from = second * 48_000 + 1000;
        let part = &samples[from * 2..(from + 46_000) * 2];
        assert!(worst_error(part, 48_000, 1000) < 0.001, "track {second}");
    }
    let starts: Vec<usize> = points
        .iter()
        .filter(|point| point.steps > 0)
        .map(|point| point.frame)
        .collect();
    assert_eq!(starts, [48_000, 96_000]);
}

#[test]
fn very_short_tracks_are_all_counted() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("short.wav");
    write_wav(&path, RATE, 0, 100);
    let files = vec![path; 40];
    for (speed, pitch) in [(1.0, 1.0), (2.0, 1.0), (0.5, 1.3)] {
        let (samples, points) = render(&files, RATE, speed, pitch);
        let steps: usize = points.iter().map(|point| point.steps).sum();
        assert_eq!(steps, 39, "at {speed}x");
        let expected = (4000.0 / speed) as usize;
        assert!((samples.len() / 2).abs_diff(expected) <= 1);
    }
}

#[test]
fn speed_changes_length_but_not_pitch() {
    let files = &formats()[1].files;
    for speed in [0.5, 0.9, 1.5, 2.0] {
        let (samples, points) = render(files, RATE, speed, 1.0);
        let expected = (2.0 * LEN as f64 / speed) as usize;
        assert!((samples.len() / 2).abs_diff(expected) <= 1, "{speed}x");
        assert!(strength(&samples, RATE, LEFT_HZ) > 0.25, "{speed}x");

        let next = points.iter().find(|point| point.steps > 0).unwrap();
        assert!(next.frame.abs_diff(expected / 2) <= 1, "{speed}x");
        let last = points.last().unwrap();
        let end = last.secs + (samples.len() / 2 - last.frame) as f64 * speed / f64::from(RATE);
        assert!((end - 1.5).abs() < 0.001, "{speed}x ends at {end}");
    }
}

#[test]
fn pitch_changes_the_note_but_not_the_length() {
    let files = &formats()[1].files;
    for pitch in [0.5, 1.5, 2.0] {
        let (samples, _) = render(files, RATE, 1.0, pitch);
        assert_eq!(samples.len() / 2, 2 * LEN, "{pitch}x");
        // Find the loudest note within 2%. A semitone is 6%.
        let wanted = LEFT_HZ * pitch;
        let (note, level) = (-40..=40)
            .map(|step| wanted * (1.0 + f64::from(step) * 0.0005))
            .map(|hz| (hz, strength(&samples, RATE, hz)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert!((note / wanted - 1.0).abs() < 0.004, "{pitch}x: {note} Hz");
        assert!(level > 0.2, "{pitch}x: {level}");
        assert!(strength(&samples, RATE, LEFT_HZ) < 0.03, "{pitch}x");
    }
}

#[test]
fn stretched_audio_stays_in_time() {
    // Silence, except for a burst of tone from 1.0 to 1.1 seconds.
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("burst.wav");
    write_wav(&path, RATE, 0, 2 * RATE as usize);
    let mut data = std::fs::read(&path).unwrap();
    for (i, byte) in data[44..].iter_mut().enumerate() {
        if !(RATE as usize..RATE as usize * 11 / 10).contains(&(i / 4)) {
            *byte = 0;
        }
    }
    std::fs::write(&path, data).unwrap();

    for speed in [0.5, 1.5, 2.0] {
        let (samples, _) = render(std::slice::from_ref(&path), RATE, speed, 1.0);
        let energy = |frame: &[f32; 2]| f64::from(frame[0]).powi(2);
        let total: f64 = samples.as_chunks::<2>().0.iter().map(energy).sum();
        let centre: f64 = samples
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .map(|(i, frame)| i as f64 * energy(frame))
            .sum::<f64>()
            / total
            / f64::from(RATE);
        assert!((centre - 1.05 / speed).abs() < 0.015, "{speed}x: {centre}");
    }
}

#[test]
fn unusable_files_are_errors() {
    let folder = tempfile::tempdir().unwrap();
    let text = folder.path().join("song.mp3");
    std::fs::write(&text, "this is not music ".repeat(2000)).unwrap();
    let empty = folder.path().join("empty.flac");
    std::fs::write(&empty, "").unwrap();
    for path in [text, empty, folder.path().join("missing.mp3")] {
        assert!(TrackReader::open(&path).is_err(), "{path:?}");
    }
}

#[test]
fn a_file_cut_short_plays_up_to_the_cut() {
    let folder = tempfile::tempdir().unwrap();
    for name in ["a.mp3", "a.flac", "a.opus"] {
        let data = std::fs::read(fixture(name)).unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, &data[..data.len() / 2]).unwrap();
        let mut reader = open(&path);
        let mut samples = Vec::new();
        while reader.read(&mut samples).unwrap_or(false) {}
        let frames = samples.len() / 2;
        assert!(frames > LEN / 4 && frames < LEN * 3 / 4, "{name}: {frames}");
    }
}
