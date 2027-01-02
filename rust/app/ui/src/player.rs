//! The small player at the bottom, and the large one.
//!
//! Both keep a slot for the cover, which [`crate::stage`] moves between them.

use leptos::prelude::*;
use zofio_core::ipc::PlayerCommand;
use zofio_core::{Repeat, Track};

use crate::app::use_app;
use crate::icon::{Glyph, Icon, IconButton};
use crate::parts::{FavoriteButton, Picture, UNKNOWN_ARTIST, clock, icon_of};
use crate::sheet::{Queue, Sheet, Spot};
use crate::swipe::{Swipe, Way};

/// The wave is drawn this long, which is wider than any player.
const WAVE_LENGTH: u32 = 2400;
/// From crest to crest. Also in `style.css`.
const WAVE_STEP: u32 = 48;

/// Title and artist. They come in anew for every song.
#[component]
fn Names() -> impl IntoView {
    let app = use_app();
    let names = Memo::new(move |_| {
        app.player.with(|now| {
            let (title, artist) = now.names()?;
            let artist = artist.unwrap_or(UNKNOWN_ARTIST);
            Some((title.to_owned(), artist.to_owned()))
        })
    });
    move || {
        names.get().map(|(title, artist)| {
            view! {
                <span class="names">
                    <span class="name" dir="auto">{title}</span>
                    <span class="by" dir="auto">{artist}</span>
                </span>
            }
        })
    }
}

/// Becomes a triangle or two bars.
#[component]
fn PlayButton() -> impl IntoView {
    let app = use_app();
    let label = move || if app.playing.get() { "Pause" } else { "Play" };
    view! {
        <button
            class="play"
            class:playing=app.playing
            aria-label=label
            title=label
            on:click=move |_| app.play_or_pause()
        >
            <span class="play-shape" aria-hidden="true">
                <i></i>
                <i></i>
            </span>
        </button>
    }
}

/// How far the song is. The line waves while music plays and is calm while it does not.
#[component]
fn Wave() -> impl IntoView {
    let app = use_app();
    // Where the user is dragging to, so that playback does not pull it back.
    let dragged = RwSignal::new(None::<f64>);
    let length = Memo::new(move |_| app.player.with(|now| now.duration_ms.unwrap_or(0).max(1)));
    let position = Memo::new(move |_| {
        let now = app.player.with(|now| now.position_ms as f64);
        dragged.get().unwrap_or(now)
    });
    // A broadcast has no length, so the line has neither an end nor a handle.
    let is_waiting = Memo::new(move |_| {
        app.player
            .with(|now| now.on_air.as_ref().is_some_and(|a| a.is_waiting))
    });
    let part = move || {
        if app.is_radio.get() {
            return "100%".to_owned();
        }
        let part = (position.get() / length.get() as f64).clamp(0.0, 1.0);
        format!("{:.3}%", part * 100.0)
    };
    let read = |text: String| text.parse::<f64>().unwrap_or_default();
    let path = {
        let half = WAVE_STEP / 2;
        let bends = WAVE_LENGTH / half;
        let more = (1..bends).map(|_| format!("t{half} 0"));
        format!(
            "M0 12q{} -14 {half} 0{}",
            half / 2,
            more.collect::<String>()
        )
    };
    view! {
        <div
            class="wave"
            class:moving=move || app.playing.get() && !is_waiting.get()
            class:live=app.is_radio
            class:dragged=move || dragged.get().is_some()
            style=("--part", part)
        >
            <div class="wave-rest"></div>
            <div class="wave-done">
                <svg
                    width=WAVE_LENGTH
                    height="24"
                    viewBox=format!("0 0 {WAVE_LENGTH} 24")
                    aria-hidden="true"
                >
                    <path d=path />
                </svg>
            </div>
            <div class="wave-dot"></div>
            <input
                type="range"
                aria-label="Position"
                aria-valuetext=move || clock(position.get() as u64)
                min="0"
                max=length
                step="100"
                disabled=app.is_radio
                prop:value=position
                on:input:target=move |event| dragged.set(Some(read(event.target().value())))
                on:change:target=move |event| {
                    let to = read(event.target().value());
                    app.player.update(|now| now.position_ms = to as u64);
                    dragged.set(None);
                    app.control(PlayerCommand::Seek(to as u64));
                }
            />
        </div>
        <div class="times">
            <span>
                {move || match (app.is_radio.get(), app.playing.get(), is_waiting.get()) {
                    (false, ..) => clock(position.get() as u64),
                    (true, true, true) => "Connecting…".to_owned(),
                    (true, true, false) => "Live".to_owned(),
                    (true, false, _) => "Paused".to_owned(),
                }}
            </span>
            <span>
                {move || {
                    let length = app.player.with(|now| now.duration_ms);
                    let unknown = if app.is_radio.get() { "Radio" } else { "--:--" };
                    length.map_or(unknown.to_owned(), clock)
                }}
            </span>
        </div>
    }
}

/// The small player. It grows when YouTube's player needs the room.
#[component]
pub fn Deck() -> impl IntoView {
    let app = use_app();
    let has_track = Memo::new(move |_| app.track.with(Option::is_some));
    let swipe = Swipe::new();
    let open = move || app.player_open.set(true);
    view! {
        <section
            class="deck"
            class:shown=has_track
            class:big=app.online.is_loaded
            inert=move || !has_track.get()
            aria-label="Player"
        >
            <div class="slot" node_ref=app.stage.small></div>
            <button
                class="deck-names"
                aria-label="Open player"
                style:transform=move || {
                    let (x, _) = swipe.by.get();
                    (x != 0.0).then(|| format!("translateX({}px)", x * 0.4))
                }
                on:click=move |_| {
                    if !swipe.was_swipe() {
                        open();
                    }
                }
                on:pointerdown=move |event| swipe.begin(&event)
                on:pointermove=move |event| swipe.follow(&event)
                on:pointerup=move |event| match swipe.end(&event) {
                    Some(Way::Up) => open(),
                    Some(Way::Left) => app.control(PlayerCommand::Next),
                    Some(Way::Right) => app.control(PlayerCommand::Previous),
                    _ => {}
                }
                on:pointercancel=move |_| swipe.cancel()
            >
                <Names />
            </button>
            <div class="deck-wave">
                <Wave />
            </div>
            <div class="deck-buttons">
                <IconButton
                    class="previous"
                    icon=Icon::Previous
                    label="Previous"
                    on_press=move || app.control(PlayerCommand::Previous)
                />
                <PlayButton />
                <IconButton
                    class="next"
                    icon=Icon::Next
                    label="Next"
                    on_press=move || app.control(PlayerCommand::Next)
                />
            </div>
            <div class="deck-more">
                <FavoriteButton track=app.track />
                <IconButton
                    icon=Icon::Queue
                    label="Up next"
                    on_press=move || app.sheet.set(Some(Sheet::Queue))
                />
                <IconButton icon=Icon::Down class="enlarge" label="Open player" on_press=open />
            </div>
        </section>
    }
}

#[component]
pub fn PlayerScreen() -> impl IntoView {
    let app = use_app();
    let is_open = app.player_open;
    let swipe = Swipe::new();
    let pulled = Memo::new(move |_| swipe.by.get().1.max(0.0));
    Effect::new(move || app.stage.pulled.set(pulled.get()));
    let sideways = move || {
        let (x, _) = swipe.by.get();
        (x != 0.0).then(|| format!("translateX({}px)", x * 0.4))
    };
    let shuffled = Memo::new(move |_| app.player.with(|now| now.shuffle));
    let repeat = Memo::new(move |_| app.player.with(|now| now.repeat));
    let place = move || {
        app.player
            .with(|now| format!("{} of {}", now.place + 1, now.queue_length))
    };
    let menu = move || {
        if let Some(song) = app.track.get_untracked() {
            let spot = Spot::Player;
            app.sheet.set(Some(Sheet::Song { song, spot }));
        }
    };
    view! {
        <div
            class="player"
            class:open=is_open
            class:pulled=move || { pulled.get() > 0.0 }
            style:transform=move || {
                let pulled = pulled.get();
                (pulled > 0.0).then(|| format!("translateY({pulled}px)"))
            }
            inert=move || !is_open.get()
            role="dialog"
            aria-label="Player"
        >
            <div class="player-main">
                <div
                    class="player-grab"
                    on:pointerdown=move |event| swipe.begin(&event)
                    on:pointermove=move |event| swipe.follow(&event)
                    on:pointerup=move |event| match swipe.end(&event) {
                        Some(Way::Down) => is_open.set(false),
                        Some(Way::Up) if !app.is_wide.get_untracked() => {
                            app.sheet.set(Some(Sheet::Queue));
                        }
                        Some(Way::Left) => app.control(PlayerCommand::Next),
                        Some(Way::Right) => app.control(PlayerCommand::Previous),
                        _ => {}
                    }
                    on:pointercancel=move |_| swipe.cancel()
                >
                    <header>
                        <IconButton
                            icon=Icon::Down
                            label="Close player"
                            on_press=move || is_open.set(false)
                        />
                        <span>{place}</span>
                        <IconButton icon=Icon::More label="More" on_press=menu />
                    </header>
                    <div class="slot" node_ref=app.stage.large></div>
                    <div class="player-names" style:transform=sideways>
                        <Names />
                        <FavoriteButton track=app.track />
                    </div>
                </div>
                <Wave />
                <div class="player-buttons" class:live=app.is_radio>
                    <IconButton
                        class="toggle"
                        icon=Icon::Shuffle
                        label="Shuffle"
                        active=shuffled
                        on_press=move || {
                            app.control(PlayerCommand::Shuffle(!shuffled.get_untracked()));
                        }
                    />
                    <IconButton
                        class="large"
                        icon=Icon::Previous
                        label="Previous"
                        on_press=move || app.control(PlayerCommand::Previous)
                    />
                    <PlayButton />
                    <IconButton
                        class="large"
                        icon=Icon::Next
                        label="Next"
                        on_press=move || app.control(PlayerCommand::Next)
                    />
                    <IconButton
                        class="toggle"
                        icon=Signal::derive(move || {
                            if repeat.get() == Repeat::One { Icon::RepeatOne } else { Icon::Repeat }
                        })
                        label=Signal::derive(move || {
                            match repeat.get() {
                                Repeat::Off => "Repeat all",
                                Repeat::All => "Repeat this song",
                                Repeat::One => "Do not repeat",
                            }
                                .to_owned()
                        })
                        active=Signal::derive(move || repeat.get() != Repeat::Off)
                        on_press=move || {
                            let next = match repeat.get_untracked() {
                                Repeat::Off => Repeat::All,
                                Repeat::All => Repeat::One,
                                Repeat::One => Repeat::Off,
                            };
                            app.control(PlayerCommand::Repeat(next));
                        }
                    />
                </div>
                <UpNext />
            </div>
            <Show when=move || app.is_wide.get() && is_open.get()>
                <Queue />
            </Show>
        </div>
    }
}

/// The song after this one. Opens the queue.
#[component]
fn UpNext() -> impl IntoView {
    let app = use_app();
    let next = Memo::new(move |_| -> Option<Track> {
        let (place, repeat) = app.player.with(|now| (now.place, now.repeat));
        app.queue.with(|queue| {
            let next = match repeat {
                Repeat::One => queue.get(place),
                Repeat::All => queue.get(place + 1).or(queue.first()),
                Repeat::Off => queue.get(place + 1),
            };
            next.map(|entry| entry.track.clone())
        })
    });
    view! {
        <button class="up-next" on:click=move |_| app.sheet.set(Some(Sheet::Queue))>
            {move || {
                let (title, artwork, fallback) = next
                    .get()
                    .map_or(
                        ("Nothing after this".to_owned(), None, Icon::Note),
                        |track| {
                            let icon = icon_of(&track);
                            (track.title, track.artwork, icon)
                        },
                    );
                view! {
                    <Picture artwork fallback size=120 />
                    <span class="song-text">
                        <span class="song-artist">
                            {if app.is_radio.get() { "Next station" } else { "Up next" }}
                        </span>
                        <span class="song-title" dir="auto">{title}</span>
                    </span>
                }
            }}
            <Glyph icon=Icon::Queue />
        </button>
    }
}
