//! A small player for trying the engine without the app.

use std::error::Error;
use std::io::{BufRead, stdin};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use zofio_audio::{Event, Player, Snapshot};
use zofio_core::{Source, Track};
use zofio_library::{Store, scan};

const HELP: &str = "\
Usage:
  zofio scan <database> <folder>...       Index folders. Pictures go next to the database.
  zofio play [--volume 0-1] <path>...     Play files, folders, or a database made by scan.

While playing, type a command and press Return:
  p        pause or resume        n / b    next / back
  s 1:30   go to 1:30             g 3      play the 3rd song
  v 0.5    volume                 x 1.25   speed
  k 0.9    pitch                  h        shuffle on or off
  l        list the queue         q        quit";

type Outcome = Result<(), Box<dyn Error>>;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["scan", database, folders @ ..] if !folders.is_empty() => {
            index(Path::new(database), folders)
        }
        ["play"] | ["play", "--volume"] | ["play", "--volume", _] => {
            Err("add the songs or the folder to play, for example: zofio play ~/Music".into())
        }
        ["play", "--volume", volume, paths @ ..] if !paths.is_empty() => volume
            .parse()
            .map_err(|_| format!("'{volume}' is not a volume").into())
            .and_then(|volume| play(paths, volume)),
        ["play", paths @ ..] if !paths.is_empty() => play(paths, 1.0),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn index(database: &Path, folders: &[&str]) -> Outcome {
    let mut store = Store::open(database)?;
    let folders: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
    let artwork = database.with_extension("artwork");
    let result = scan(&folders, &store.file_stamps()?, &artwork, |found| {
        if found % 500 == 0 {
            println!("{found} songs so far...");
        }
    });
    store.update_tracks(&result.changed, &result.removed)?;
    for problem in &result.problems {
        eprintln!(
            "Could not read {}: {}",
            problem.path.display(),
            problem.reason
        );
    }
    println!(
        "{} new or changed, {} unchanged, {} removed. The library has {} songs.",
        result.changed.len(),
        result.unchanged,
        result.removed.len(),
        store.tracks()?.len()
    );
    Ok(())
}

/// Finds the songs for the given files, folders and databases, in that order.
fn find_songs(paths: &[&str]) -> Result<Vec<Track>, Box<dyn Error>> {
    let mut songs = Vec::new();
    for path in paths {
        let path = Path::new(path);
        if path.extension().is_some_and(|extension| extension == "db") && path.is_file() {
            songs.extend(Store::open(path)?.tracks()?);
        } else if path.is_file() {
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            let source = Source::File {
                path: path.to_string_lossy().into_owned(),
            };
            songs.push(Track::new(source, title));
        } else {
            let folder = [path.to_owned()];
            let artwork = std::env::temp_dir().join("zofio-cli-artwork");
            let found = scan(&folder, &Default::default(), &artwork, |_| {});
            if let Some(problem) = found.problems.first() {
                return Err(format!("{}: {}", problem.path.display(), problem.reason).into());
            }
            songs.extend(found.changed.into_iter().map(|song| song.track));
        }
    }
    Ok(songs)
}

fn play(paths: &[&str], volume: f32) -> Outcome {
    let songs = find_songs(paths)?;
    if songs.is_empty() {
        return Err("no songs were found".into());
    }
    let (player, events) = Player::new();
    player.set_volume(volume);
    player.play(songs.clone(), 0);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut shown = None;
            for event in events {
                match event {
                    Event::Changed => {
                        let now = player.snapshot();
                        if now.index != shown {
                            shown = now.index;
                            println!("{}", describe(&now));
                        }
                    }
                    Event::QueueEnded => println!("The end. Type p to play the last song again."),
                    Event::TrackFailed { track, reason } => {
                        eprintln!("Skipped {}: {reason}", track.title);
                    }
                    Event::OutputFailed { reason } => eprintln!("No sound: {reason}"),
                }
            }
        });
        for line in stdin().lock().lines().map_while(Result::ok) {
            let mut words = line.split_whitespace();
            let command = (words.next().unwrap_or_default(), words.next());
            if command.0 == "q" {
                break;
            }
            if !control(&player, &songs, command) {
                eprintln!("{HELP}");
            }
        }
        player.shut_down();
    });
    Ok(())
}

/// Returns `false` if the command makes no sense.
fn control(player: &Player, songs: &[Track], command: (&str, Option<&str>)) -> bool {
    let now = player.snapshot();
    let number = || command.1.and_then(|value| value.parse::<f64>().ok());
    match command {
        ("p", None) if now.status == zofio_audio::Status::Playing => player.pause(),
        ("p", None) => player.resume(),
        ("n", None) => player.next(),
        ("b", None) => player.previous(),
        ("h", None) => player.set_shuffle(!now.shuffle),
        ("l", None) => {
            for (number, song) in (1..).zip(songs) {
                println!("{number:4}  {}", name(song));
            }
        }
        ("", None) => println!("{}", describe(&now)),
        ("s", Some(time)) => match parse_time(time) {
            Some(time) => player.seek(time),
            None => return false,
        },
        ("g", Some(place)) => match place.parse::<usize>() {
            Ok(place) if (1..=songs.len()).contains(&place) => player.jump_to(place - 1),
            _ => return false,
        },
        ("v" | "x" | "k", Some(_)) => match (command.0, number()) {
            ("v", Some(value)) => player.set_volume(value as f32),
            ("x", Some(value)) => player.set_speed(value),
            ("k", Some(value)) => player.set_pitch(value),
            _ => return false,
        },
        _ => return false,
    }
    true
}

fn describe(now: &Snapshot) -> String {
    let Some(track) = &now.track else {
        return "Nothing is playing.".to_owned();
    };
    let length = now.duration.map_or("?".to_owned(), clock);
    format!(
        "{:?}: {} [{} / {length}]",
        now.status,
        name(track),
        clock(now.position)
    )
}

fn name(track: &Track) -> String {
    match &track.artist {
        Some(artist) => format!("{} - {artist}", track.title),
        None => track.title.clone(),
    }
}

fn clock(time: Duration) -> String {
    format!("{}:{:02}", time.as_secs() / 60, time.as_secs() % 60)
}

/// Accepts seconds (`90`) or minutes and seconds (`1:30`).
fn parse_time(text: &str) -> Option<Duration> {
    let (minutes, seconds) = text.split_once(':').unwrap_or(("0", text));
    let seconds = minutes.parse::<u32>().ok()? as f64 * 60.0 + seconds.parse::<f64>().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_understood() {
        let time = |text| parse_time(text).map(|time| time.as_millis());
        assert_eq!(time("1:30"), Some(90_000));
        assert_eq!(time("7.5"), Some(7_500));
        for wrong in ["", "x", "-5", "1:-90", "1:2:3", "NaN", "inf"] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
        assert_eq!(clock(Duration::from_secs(3661)), "61:01");
    }
}
