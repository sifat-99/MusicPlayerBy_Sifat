//! Tells whether a music video and a song are the same piece of music.
//!
//! Playlists on YouTube are full of videos. Their titles name the song, but also the film, the
//! label and the quality, and names from other alphabets are spelled in many ways.

/// Whether a video with this title, from this artist or channel, shows this song.
pub fn is_same(video: &str, channel: &str, song: &str, artist: &str) -> bool {
    let shown = words(&format!("{video} {channel}"));
    let has = |word: &String| shown.iter().any(|other| are_alike(word, other));
    let mut title = words(&without_brackets(song));
    if title.is_empty() {
        title = words(song);
    }
    // One word may be written as two: `Dintake` and `Din Take`.
    let joined = shown.concat();
    let is_named = !title.is_empty() && (title.iter().all(has) || joined.contains(&title.concat()));
    let artists = words(artist);
    let mut artists = artists.iter().filter(|word| word.chars().count() > 1);
    is_named && artists.any(has)
}

/// The title without what is in brackets, which is hardly ever part of the name.
pub fn without_brackets(title: &str) -> String {
    let mut depth = 0;
    title
        .chars()
        .filter(|sign| {
            match sign {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth = (depth - 1).max(0);
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect()
}

fn words(text: &str) -> Vec<String> {
    // Vowel signs of Indian alphabets are marks, which belong to the word as well.
    let is_sign = |sign: char| {
        sign.is_whitespace() || sign.is_ascii_punctuation() || "–—।•·“”‘’".contains(sign)
    };
    text.to_lowercase()
        .split(is_sign)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Long words may differ in a letter or two: `Choke` and `Chokhe`, `Bhoreche` and `Bhorechhe`.
fn are_alike(one: &str, other: &str) -> bool {
    if one == other {
        return true;
    }
    let (one, other): (Vec<char>, Vec<char>) = (one.chars().collect(), other.chars().collect());
    let allowed = match one.len().min(other.len()) {
        0..=4 => 0,
        5..=7 => 1,
        _ => 2,
    };
    one.len().abs_diff(other.len()) <= allowed
        && one.first() == other.first()
        && distance(&one, &other) <= allowed
}

/// How many letters have to be added, removed or changed.
fn distance(one: &[char], other: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (i, a) in one.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, b) in other.iter().enumerate() {
            let changed = before + usize::from(a != b);
            before = row[j + 1];
            row[j + 1] = changed.min(before + 1).min(row[j] + 1);
        }
    }
    row[other.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_song_is_recognized() {
        for (video, channel, song, artist) in [
            (
                "Dai Dai",
                "Shakira & Burna Boy",
                "Dai Dai",
                "Shakira & Burna Boy",
            ),
            (
                "Aurthohin _ Chaite Paro 2008 (Official)",
                "Desi Rock",
                "Chaite Paro 2008",
                "Aurthohin",
            ),
            (
                "Shitom Ahmed - Chorabali Lofi [Lyrics]",
                "A Book",
                "Chorabali (lofi)",
                "Shitom Ahmed",
            ),
            (
                "Tare Ami Choke Dekhini",
                "Kishore Kumar",
                "Tare Ami Chokhe Dekhini",
                "Kishore Kumar",
            ),
            (
                "Aaj Ei Din Take-Video Song |Kishore Kumar",
                "A Label",
                "Aaj Ei Dintake",
                "Kishore Kumar",
            ),
            (
                "চির অধরা | Miftah Zaman",
                "A Book",
                "চির অধরা",
                "Miftah Zaman",
            ),
        ] {
            assert!(is_same(video, channel, song, artist), "{video}");
        }
    }

    #[test]
    fn other_songs_are_not() {
        for (video, channel, song, artist) in [
            (
                "Kobe | Official Music Video",
                "Nemesis",
                "Nemesis",
                "Bobby Krlic & Joe Thwaites",
            ),
            (
                "Bangladesh",
                "Arfin Rumey",
                "Hridoy Amar Bangladesh",
                "Arfin Rumey",
            ),
            (
                "Khuje Khuje (solo)",
                "Porshi",
                "Khuje Khuje",
                "Shafiq Tuhin",
            ),
            (
                "Dukkho Bilash | Artcell",
                "A Label",
                "Bahulaha Banayera Gai",
                "Rameshraj",
            ),
            ("Tumi", "Rain", "Tomi", "Rain"),
            ("Anything", "Rain", "", "Rain"),
        ] {
            assert!(!is_same(video, channel, song, artist), "{video}");
        }
    }

    #[test]
    fn brackets_are_left_out() {
        assert_eq!(without_brackets("Rain (feat. [Sun]) again"), "Rain  again");
        assert_eq!(without_brackets("Rain) and sun"), "Rain and sun");
    }
}
