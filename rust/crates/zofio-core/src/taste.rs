//! Chooses songs that the user may like, from what they have played in this app.

use std::collections::HashMap;

use crate::{Track, TrackKey};

/// Songs further down in a list count less, but not by much.
const EVENNESS: f64 = 10.0;
/// How many songs of one artist are enough.
const MOST_OF_ONE: usize = 3;
/// Starting points come from the first ones of each list, so that they are not always the same.
const TOP: usize = 12;

/// Up to `count` different songs to look for similar ones of. Each list begins with what
/// matters most, and all of them have the same say.
pub fn starting_points(lists: &[&[Track]], count: usize, seed: u64) -> Vec<Track> {
    let mut random = fastrand::Rng::with_seed(seed);
    let mut lists: Vec<Vec<&Track>> = lists
        .iter()
        .map(|list| {
            let online = list.iter().filter(|track| track.is_online());
            let mut list: Vec<&Track> = online.take(TOP).collect();
            random.shuffle(&mut list);
            list
        })
        .collect();
    let mut chosen: Vec<Track> = Vec::new();
    while chosen.len() < count && lists.iter().any(|list| !list.is_empty()) {
        for list in &mut lists {
            if let Some(track) = list.pop()
                && chosen.len() < count
                && !chosen.contains(track)
            {
                chosen.push(track.clone());
            }
        }
    }
    chosen
}

/// The best of several lists of similar songs, without those in `known`. A song that is in many
/// of them fits best.
pub fn choose(lists: &[Vec<Track>], known: &[Track], count: usize) -> Vec<Track> {
    let mut scores: HashMap<TrackKey, (f64, usize, &Track)> = HashMap::new();
    let all = lists.iter().flat_map(|list| list.iter().enumerate());
    for (order, (rank, track)) in all.enumerate() {
        let score = scores.entry(track.key()).or_insert((0.0, order, track));
        score.0 += 1.0 / (EVENNESS + rank as f64);
    }
    for track in known {
        scores.remove(&track.key());
    }
    let mut ranked: Vec<(f64, usize, &Track)> = scores.into_values().collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut waiting: Vec<&Track> = ranked.into_iter().map(|(_, _, track)| track).collect();

    let mut chosen: Vec<Track> = Vec::new();
    let mut of_artist: HashMap<Option<&str>, usize> = HashMap::new();
    while chosen.len() < count {
        waiting.retain(|track| {
            let is_named = track.artist.is_some();
            !is_named || of_artist.get(&track.artist.as_deref()) < Some(&MOST_OF_ONE)
        });
        // The same artist twice in a row only if there is nobody else.
        let last = chosen.last().map(|track| track.artist.clone());
        let next = waiting
            .iter()
            .position(|track| last.as_ref() != Some(&track.artist))
            .unwrap_or(0);
        if waiting.is_empty() {
            break;
        }
        let track = waiting.remove(next);
        *of_artist.entry(track.artist.as_deref()).or_default() += 1;
        chosen.push(track.clone());
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;

    fn song(id: &str, artist: &str) -> Track {
        let video_id = id.to_owned();
        let mut track = Track::new(Source::Online { video_id }, id);
        track.artist = Some(artist.to_owned());
        track
    }

    fn titles(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|track| track.title.as_str()).collect()
    }

    #[test]
    fn songs_in_many_lists_come_first_and_known_ones_not_at_all() {
        let (a, b, c) = (song("a", "A"), song("b", "B"), song("c", "C"));
        let lists = [
            vec![a.clone(), b.clone(), c.clone()],
            vec![c.clone()],
            vec![b.clone(), c.clone()],
        ];
        assert_eq!(titles(&choose(&lists, &[], 9)), ["c", "b", "a"]);
        assert_eq!(titles(&choose(&lists, &[c], 1)), ["b"]);
        assert!(choose(&[], &[], 9).is_empty());
    }

    #[test]
    fn no_artist_takes_over() {
        let mut list: Vec<Track> = (0..6).map(|i| song(&format!("a{i}"), "A")).collect();
        list.extend([song("b", "B"), song("c", "C")]);
        let chosen = choose(&[list], &[], 9);
        assert_eq!(titles(&chosen), ["a0", "b", "a1", "c", "a2"]);
    }

    #[test]
    fn every_list_has_a_say_in_where_to_start() {
        let songs = |name: &str| -> Vec<Track> {
            (0..20).map(|i| song(&format!("{name}{i}"), name)).collect()
        };
        let (played, liked) = (songs("p"), songs("l"));
        let file = Track::new(Source::File { path: "/a".into() }, "file");
        let starts = starting_points(&[&played, &liked, &[file]], 6, 1);
        let of = |name: &str| starts.iter().filter(|s| s.title.starts_with(name)).count();
        assert_eq!((starts.len(), of("p"), of("l")), (6, 3, 3));
        let others = starting_points(&[&played, &liked], 6, 2);
        assert_ne!(starts, others);
        assert_eq!(
            starting_points(&[&played[..1], &played[..1]], 6, 1).len(),
            1
        );
        assert!(starting_points(&[], 6, 1).is_empty());
    }
}
