use std::str::FromStr;

use thiserror::Error;

/// An app version such as `2.0.0+36499`, with or without a leading `v`.
///
/// Field order matters: it defines which version is newer. Unlike SemVer, the build
/// number counts, because this project raises it for every release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppVersion {
    major: u32,
    minor: u32,
    patch: u32,
    /// `false` for pre-releases such as `3.0.0-beta.1`, which sort before the release.
    /// Pre-releases of the same version are not ordered among themselves.
    stable: bool,
    build: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("`{0}` is not a version like 1.2.3 or v1.2.3+45")]
pub struct VersionError(String);

impl AppVersion {
    /// Whether `latest` should be offered to someone running `self`.
    pub fn is_older_than(&self, latest: &AppVersion) -> bool {
        // A build number is only comparable when both sides have one.
        if self.build.is_none() || latest.build.is_none() {
            let without_build = |v: &AppVersion| AppVersion { build: None, ..*v };
            return without_build(self) < without_build(latest);
        }
        self < latest
    }
}

impl FromStr for AppVersion {
    type Err = VersionError;

    /// Requires all three numbers. Early releases were tagged `v1` and `v8`; reading
    /// `v8` as 8.0.0 would force an "update" to an older app.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        parse(text).ok_or_else(|| VersionError(text.to_owned()))
    }
}

fn parse(text: &str) -> Option<AppVersion> {
    let text = text.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let (text, build) = match text.split_once('+') {
        Some((rest, build)) => (rest, Some(number(build)?)),
        None => (text, None),
    };
    let (text, stable) = match text.split_once('-') {
        Some((_, "")) => return None,
        Some((rest, _)) => (rest, false),
        None => (text, true),
    };
    let mut parts = text.split('.').map(number);
    let version = AppVersion {
        major: parts.next()??,
        minor: parts.next()??,
        patch: parts.next()??,
        stable,
        build,
    };
    parts.next().is_none().then_some(version)
}

/// Digits only: `u32::from_str` would also accept `+5`.
fn number(text: &str) -> Option<u32> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())?
}
