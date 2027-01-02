//! Models and rules shared by the ZOFIO backend and UI. This crate does no I/O.

pub mod favorites;
pub mod filename;
pub mod folder;
pub mod ipc;
pub mod library;
pub mod online_player;
pub mod playlist;
pub mod queue;
pub mod radio;
pub mod session;
pub mod settings;
pub mod taste;
pub mod track;
pub mod version;
pub mod youtube;

pub use favorites::Favorites;
pub use online_player::OnlinePlayer;
pub use playlist::Playlist;
pub use queue::{Queue, Repeat};
pub use session::{Listening, Session};
pub use settings::{AppMode, Settings};
pub use track::{Artwork, Source, Track, TrackKey};
pub use version::{AppVersion, VersionError};
