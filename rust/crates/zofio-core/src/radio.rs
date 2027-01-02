//! Which radio stations to look for.

use serde::{Deserialize, Serialize};

/// The stations that most people listen to come first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", content = "value", rename_all = "snake_case")]
pub enum StationChoice {
    Everything,
    /// In English and in small letters, such as `bengali`.
    Language(String),
    /// A kind of music, such as `bollywood`.
    Tag(String),
    /// Part of the name.
    Name(String),
}
