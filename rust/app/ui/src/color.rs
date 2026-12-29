//! Colours that follow from the user's accent colour.

/// The accents to choose from: ZOFIO's gold, then the ones the Flutter app had.
pub const CHOICES: &[(&str, u32)] = &[
    ("Gold", 0xEDC25E),
    ("Deep purple", 0x673AB7),
    ("Blue", 0x2196F3),
    ("Red", 0xF44336),
    ("Green", 0x4CAF50),
    ("Orange", 0xFF9800),
    ("Pink", 0xE91E63),
    ("Teal", 0x009688),
    ("Indigo", 0x3F51B5),
    ("Cyan", 0x00BCD4),
    ("Lime", 0xCDDC39),
    ("Purple", 0x9C27B0),
    ("Blue grey", 0x607D8B),
    ("Brown", 0x795548),
    ("Deep orange", 0xFF5722),
    ("Light green", 0x69F0AE),
    ("Light indigo", 0x536DFE),
    ("Light orange", 0xFFAB40),
    ("Light pink", 0xFF4081),
    ("Light purple", 0xE040FB),
    ("Light red", 0xFF5252),
    ("Light teal", 0x64FFDA),
    ("Yellow", 0xFFFF00),
    ("Grey", 0x9E9E9E),
];

/// The page's background, as set in `style.css`.
const BACKGROUND: u32 = 0x0A0A0A;
/// The contrast that WCAG AA asks of normal text.
const READABLE: f64 = 4.5;

/// CSS variables for an accent: the colour itself, a version that is readable as text on
/// the dark background, and a colour for icons on top of the accent.
pub fn css_variables(accent: u32) -> String {
    let [r, g, b] = channels(accent);
    let [tr, tg, tb] = channels(readable(accent));
    let on_accent = if contrast(accent, 0) >= contrast(accent, 0xFFFFFF) {
        "#000"
    } else {
        "#fff"
    };
    format!("--accent:{r} {g} {b};--accent-text:{tr} {tg} {tb};--on-accent:{on_accent}")
}

/// Mixes in just enough white to be readable.
fn readable(accent: u32) -> u32 {
    (0..=100)
        .map(|percent| lighten(accent, percent))
        .find(|&color| contrast(color, BACKGROUND) >= READABLE)
        .unwrap_or(0xFFFFFF)
}

fn lighten(color: u32, percent: u32) -> u32 {
    channels(color)
        .into_iter()
        .map(|channel| channel + (255 - channel) * percent / 100)
        .fold(0, |color, channel| color << 8 | channel)
}

fn channels(color: u32) -> [u32; 3] {
    [16, 8, 0].map(|shift| color >> shift & 0xFF)
}

fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(color: u32) -> f64 {
    let [r, g, b] = channels(color).map(|channel| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accent_is_readable() {
        assert!((contrast(0, 0xFFFFFF) - 21.0).abs() < 0.001);
        for &(name, color) in CHOICES.iter().chain(&[("Black", 0)]) {
            assert!(contrast(readable(color), BACKGROUND) >= READABLE, "{name}");
            let best = contrast(color, 0).max(contrast(color, 0xFFFFFF));
            assert!(best >= READABLE, "{name}");
        }
        // Colours that are fine already stay as they are.
        assert_eq!(readable(0xEDC25E), 0xEDC25E);
        assert_eq!(
            css_variables(0xEDC25E),
            "--accent:237 194 94;--accent-text:237 194 94;--on-accent:#000"
        );
    }
}
