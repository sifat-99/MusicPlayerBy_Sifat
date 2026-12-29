/// Longest file name, in bytes, accepted by common file systems.
const MAX_BYTES: usize = 255;

/// Builds a file name for a download, such as `Title - Artist.m4a`.
///
/// Letters from every script are kept. `is_taken` says whether a name already exists;
/// if so, ` (2)`, ` (3)` and so on is added, so a download never overwrites another file.
pub fn download_name(
    title: &str,
    artist: &str,
    extension: &str,
    is_taken: impl Fn(&str) -> bool,
) -> String {
    let stem = format!(
        "{} - {}",
        clean(title, "Unknown Title"),
        clean(artist, "Unknown Artist")
    );
    let extension: String = extension
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();

    let mut copy = 1u32;
    loop {
        let suffix = match copy {
            1 => format!(".{extension}"),
            n => format!(" ({n}).{extension}"),
        };
        let name = format!(
            "{}{suffix}",
            truncate(&stem, MAX_BYTES - suffix.len()).trim_end()
        );
        if !is_taken(&name) {
            return name;
        }
        copy += 1;
    }
}

fn clean(text: &str, fallback: &str) -> String {
    let replaced: String = text
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    // Leading dots hide files on Unix; trailing dots are dropped by Windows.
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == ' ');
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn truncate(text: &str, max_bytes: usize) -> &str {
    &text[..text.floor_char_boundary(max_bytes)]
}
