//! Asks YouTube Music for a little of everything, to see whether its answers are still
//! understood: `cargo run -p zofio-online --example ask -- "a song"`

use zofio_core::youtube::SearchKind;
use zofio_core::{Source, Track};
use zofio_online::{OnlineError, YouTubeMusic};

fn show(name: &str, tracks: &[Track]) {
    let part = |has: fn(&Track) -> bool| tracks.iter().filter(|track| has(track)).count();
    println!(
        "{name}: {} songs, {} with artist, {} album, {} length, {} picture",
        tracks.len(),
        part(|track| track.artist.is_some()),
        part(|track| track.album.is_some()),
        part(|track| track.duration_ms.is_some()),
        part(|track| track.artwork.is_some()),
    );
    for track in tracks.iter().take(3) {
        let artist = track.artist.as_deref().unwrap_or("?");
        println!("    {} | {artist} | {:?}", track.title, track.duration_ms);
    }
}

fn main() -> Result<(), OnlineError> {
    let text = std::env::args().nth(1).unwrap_or("rain".to_owned());
    let music = YouTubeMusic::default();
    let songs = music.search(&text, SearchKind::Songs)?;
    show("Songs", &songs);
    show("Videos", &music.search(&text, SearchKind::Videos)?);
    if let Some(Source::Online { video_id }) = songs.first().map(|song| &song.source) {
        show("Similar", &music.similar(video_id)?);
    }
    let home = music.home()?;
    show("Hits", &home.hits);
    for shelf in &home.shelves {
        println!("{}: {} playlists", shelf.title, shelf.playlists.len());
    }
    if let Some(playlist) = home.shelves.iter().flat_map(|s| &s.playlists).next() {
        show(&playlist.title, &music.playlist(&playlist.id)?);
    }
    Ok(())
}
