//! Shows which songs a playlist has, and what radio stations there are:
//! `cargo run -p zofio-online --example playlist -- "a link to a playlist"`

use std::io::Read;
use std::time::Instant;

use zofio_core::Source;
use zofio_core::radio::StationChoice;
use zofio_core::youtube::playlist_id;
use zofio_online::radio::Radio;
use zofio_online::{Entry, Versions, YouTubeMusic};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let music = YouTubeMusic::default();
    for link in std::env::args().skip(1) {
        let id = playlist_id(&link).ok_or("this is not a playlist")?;
        let start = Instant::now();
        let (title, entries) = music.playlist(&id)?;
        let count = entries.len();
        let official = entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Song(_)));
        let official = official.count();
        let found = music.songs(entries, false, &Versions::new(), &|_| {});
        println!(
            "{title}: {count} entries, {official} of them songs; {} songs found, {} left out, \
             problem: {:?}, {:.1} s",
            found.songs.len(),
            found.left_out,
            found.problem,
            start.elapsed().as_secs_f64(),
        );
    }
    let radio = Radio::default();
    let stations = radio.stations(&StationChoice::Language("bengali".to_owned()))?;
    println!("{} stations", stations.len());
    for station in stations.iter().take(6) {
        let Source::Station { url } = &station.source else {
            continue;
        };
        match radio.connect(url) {
            Ok(mut connection) => {
                let mut sound = vec![0; 100_000];
                let result = connection.sound.read_exact(&mut sound);
                let title = connection.title.lock().map(|title| title.clone());
                println!(
                    "  {}: {:?} {result:?} {title:?}",
                    station.title, connection.mime
                );
            }
            Err(error) => println!("  {}: {error}", station.title),
        }
    }
    Ok(())
}
