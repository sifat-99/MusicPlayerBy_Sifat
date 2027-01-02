//! The app's colours follow from one mood: that of the cover, or of the colour that the user
//! has chosen. `style.css` makes all its colours from the hue and the chroma.

/// The colours to choose from: ZOFIO's gold, then the ones the Flutter app had.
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
    ("Grey", 0x9E9E9E),
];

/// Hues are collected in this many groups.
const GROUPS: usize = 24;
/// Less colourful pixels are grey.
const GREY: f64 = 0.025;
/// More would be tiring on a whole screen.
const MOST: f64 = 0.13;

/// A hue in degrees and a chroma, as in CSS's `oklch()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mood {
    pub hue: f64,
    pub chroma: f64,
}

impl Mood {
    pub fn of_color(color: u32) -> Self {
        let [_, red, green, blue] = color.to_be_bytes();
        let (hue, chroma) = hue_and_chroma([red, green, blue]);
        Self {
            hue,
            chroma: chroma.min(MOST),
        }
    }

    /// The strongest colour in a picture of RGBA pixels. Skin counts for less, because there
    /// are people on most covers.
    pub fn of_picture(pixels: &[u8]) -> Self {
        let mut groups = [(0.0, 0.0, 0.0); GROUPS];
        for pixel in pixels.as_chunks::<4>().0 {
            let (hue, chroma) = hue_and_chroma([pixel[0], pixel[1], pixel[2]]);
            if chroma < GREY {
                continue;
            }
            let weight = if (25.0..85.0).contains(&hue) {
                chroma * 0.3
            } else {
                chroma
            };
            let group = (hue / 360.0 * GROUPS as f64) as usize % GROUPS;
            let (total, hues, chromas) = &mut groups[group];
            *total += weight;
            *hues += weight * hue;
            *chromas += weight * chroma;
        }
        let (total, hues, chromas) = groups
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or_default();
        // A little colour in a grey picture should not take over.
        let share = total / (pixels.len() as f64 / 4.0).max(1.0);
        if share < 0.002 {
            return Self {
                hue: 80.0,
                chroma: 0.008,
            };
        }
        Self {
            hue: hues / total,
            chroma: (chromas / total).clamp(0.045, MOST),
        }
    }

    pub fn css(self) -> String {
        format!("--hue:{:.1};--chroma:{:.3}", self.hue, self.chroma)
    }
}

/// From sRGB, by way of the OKLab colour space.
fn hue_and_chroma(color: [u8; 3]) -> (f64, f64) {
    let [red, green, blue] = color.map(|channel| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221 * red + 0.536_333 * green + 0.051_446 * blue).cbrt();
    let m = (0.211_903 * red + 0.680_700 * green + 0.107_397 * blue).cbrt();
    let s = (0.088_302 * red + 0.281_719 * green + 0.629_979 * blue).cbrt();
    let a = 1.977_998 * l - 2.428_592 * m + 0.450_594 * s;
    let b = 0.025_904 * l + 0.782_772 * m - 0.808_676 * s;
    (b.atan2(a).to_degrees().rem_euclid(360.0), a.hypot(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(colors: &[(u32, usize)]) -> Vec<u8> {
        let pixels = colors.iter().flat_map(|&(color, count)| {
            let [_, red, green, blue] = color.to_be_bytes();
            std::iter::repeat_n([red, green, blue, 255], count)
        });
        pixels.flatten().collect()
    }

    #[test]
    fn known_colors_have_their_hue() {
        for (color, hue, chroma) in [
            (0xFF0000, 29.2, 0.258),
            (0x00FF00, 142.5, 0.295),
            (0x0000FF, 264.1, 0.313),
        ] {
            let [_, red, green, blue] = u32::to_be_bytes(color);
            let found = hue_and_chroma([red, green, blue]);
            assert!((found.0 - hue).abs() < 0.2, "{color:06x}: {found:?}");
            assert!((found.1 - chroma).abs() < 0.002, "{color:06x}: {found:?}");
        }
        assert!(hue_and_chroma([128; 3]).1 < 0.001);
    }

    #[test]
    fn a_cover_gives_its_strongest_color_but_not_that_of_skin() {
        let (skin, teal, grey) = (0xD9A07C, 0x1F8A8C, 0x777777);
        let mood = Mood::of_picture(&picture(&[(grey, 300), (skin, 200), (teal, 120)]));
        assert!((180.0..220.0).contains(&mood.hue), "{mood:?}");
        // Unless there is nothing else.
        let mood = Mood::of_picture(&picture(&[(grey, 300), (skin, 200)]));
        assert!((40.0..70.0).contains(&mood.hue), "{mood:?}");
        for grey in [&[][..], &[(grey, 500)], &[(grey, 570), (teal, 2)]] {
            assert!(Mood::of_picture(&picture(grey)).chroma < 0.01);
        }
    }

    #[test]
    fn colors_become_css() {
        let gold = Mood::of_color(0xEDC25E);
        assert_eq!(gold.css(), "--hue:86.0;--chroma:0.128");
    }
}
