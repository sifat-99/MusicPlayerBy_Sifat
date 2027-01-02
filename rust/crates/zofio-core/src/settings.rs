use serde::{Deserialize, Serialize};

pub const MIN_FONT_SCALE: f32 = 0.8;
pub const MAX_FONT_SCALE: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppMode {
    Online,
    Offline,
}

/// User preferences. Missing fields take their default, so older data keeps loading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` until the user has chosen a mode on first launch.
    pub mode: Option<AppMode>,
    /// Whether music videos can be searched for. Otherwise there are only songs.
    pub music_videos: bool,
    /// Whether the app takes its colours from the cover of the current song.
    pub cover_colors: bool,
    /// As 0xRRGGBB, for when there is no cover to take the colours from.
    pub accent_color: u32,
    pub font_scale: f32,
    pub min_duration_secs: u32,
    pub ignored_paths: Vec<String>,
    /// Extra folders to scan on desktop.
    pub music_paths: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: None,
            music_videos: false,
            cover_colors: true,
            accent_color: 0xED_C2_5E,
            font_scale: 1.0,
            min_duration_secs: 0,
            ignored_paths: Vec::new(),
            music_paths: Vec::new(),
        }
    }
}

impl Settings {
    /// Brings values into range and removes duplicate or blank folders.
    pub fn normalized(mut self) -> Self {
        self.accent_color &= 0xFF_FF_FF;
        self.font_scale = if self.font_scale.is_finite() {
            self.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        } else {
            1.0
        };
        for paths in [&mut self.ignored_paths, &mut self.music_paths] {
            let mut unique: Vec<String> = Vec::with_capacity(paths.len());
            for path in paths.drain(..) {
                // A blank ignored folder would match every relative path.
                if !path.trim().is_empty() && !unique.contains(&path) {
                    unique.push(path);
                }
            }
            *paths = unique;
        }
        self
    }
}
