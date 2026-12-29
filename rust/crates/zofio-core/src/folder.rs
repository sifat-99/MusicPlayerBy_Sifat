//! Folders in the paths of any system.
//!
//! `std::path` only knows the paths of the system it was built for. ZOFIO's screens are built
//! for the web, where it does not understand Windows paths, so they need these instead.

/// The folder that contains the file or folder at `path`.
pub fn parent(path: &str) -> Option<&str> {
    let end = path.rfind(separators(path))?;
    let folder = &path[..end];
    if folder.is_empty() || folder.ends_with(':') {
        // `/` and `C:\` keep their separator.
        Some(&path[..=end])
    } else {
        Some(folder)
    }
}

/// The last part of a path.
pub fn name(path: &str) -> &str {
    let separators = separators(path);
    match path.trim_end_matches(separators).rsplit(separators).next() {
        Some(name) if !name.is_empty() => name,
        _ => path,
    }
}

/// Whether `path` is `folder` or somewhere inside it. `/Music/Popular` is not in `/Music/Pop`.
pub fn contains(folder: &str, path: &str) -> bool {
    let separators = separators(path);
    path.strip_prefix(folder.trim_end_matches(separators))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(separators))
}

/// A path as people know it, without the `\\?\` that Windows puts before full paths.
pub fn readable(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    }
}

/// Elsewhere than on Windows, `\` can be part of a name.
fn separators(path: &str) -> &'static [char] {
    let has_drive = matches!(
        path.as_bytes(),
        [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic()
    );
    if has_drive || path.starts_with(r"\\") {
        &['\\', '/']
    } else {
        &['/']
    }
}
