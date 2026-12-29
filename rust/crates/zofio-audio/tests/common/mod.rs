#![allow(dead_code)]

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

pub const RATE: u32 = 44_100;
/// Frames in each test file.
pub const LEN: usize = 66_150;
/// Files `a` and `b` are two halves of one continuous tone, encoded separately.
pub const LEFT_HZ: f64 = 441.0;
pub const RIGHT_HZ: f64 = 661.5;

/// The tone that the test files contain, at any sample rate.
pub fn tone(rate: u32, frame: usize) -> [f32; 2] {
    let at = |hz: f64| (0.3 * (frame as f64 / f64::from(rate) * hz * TAU).sin()) as f32;
    [at(LEFT_HZ), at(RIGHT_HZ)]
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Writes frames `from..from + LEN` of the tone as a 16-bit WAV file.
pub fn write_wav(path: &Path, rate: u32, from: usize, len: usize) {
    let size = (len * 4) as u32;
    let mut data = Vec::new();
    data.extend(b"RIFF");
    data.extend((36 + size).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(2u16.to_le_bytes());
    data.extend(rate.to_le_bytes());
    data.extend((rate * 4).to_le_bytes());
    data.extend(4u16.to_le_bytes());
    data.extend(16u16.to_le_bytes());
    data.extend(b"data");
    data.extend(size.to_le_bytes());
    for frame in from..from + len {
        for sample in tone(rate, frame) {
            data.extend(((sample * 32767.0).round() as i16).to_le_bytes());
        }
    }
    std::fs::write(path, data).unwrap();
}

/// Largest difference from the tone, for `samples` that start at tone frame `first`.
pub fn worst_error(samples: &[f32], rate: u32, first: usize) -> f32 {
    samples
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(i, frame)| {
            let want = tone(rate, first + i);
            [(frame[0] - want[0]).abs(), (frame[1] - want[1]).abs()]
        })
        .fold(0.0, f32::max)
}

/// Strength of one frequency in the left channel: about 0.3 for the test tone.
pub fn strength(samples: &[f32], rate: u32, hz: f64) -> f64 {
    let count = samples.len() / 2;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, frame) in samples.as_chunks::<2>().0.iter().enumerate() {
        let angle = i as f64 / f64::from(rate) * hz * TAU;
        re += f64::from(frame[0]) * angle.cos();
        im += f64::from(frame[0]) * angle.sin();
    }
    2.0 * re.hypot(im) / count as f64
}
