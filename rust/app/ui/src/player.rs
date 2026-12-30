//! The small player at the bottom, and the full one.

use leptos::{html, prelude::*};
use zofio_core::Track;
use zofio_core::ipc::{PlayerCommand, QueueEntry};

use crate::app::{App, use_app};
use crate::icon::{Icon, IconButton};
use crate::online::VideoSlot;
use crate::parts::{FavoriteButton, Picture, Slider, SongRow, VirtualList, artist_name, clock};

fn current_track(app: App) -> Memo<Option<Track>> {
    Memo::new(move |_| app.player.with(|now| now.track.clone()))
}

fn play_icon(app: App) -> Signal<Icon> {
    Signal::derive(move || {
        if app.playing.get() {
            Icon::Pause
        } else {
            Icon::Play
        }
    })
}

fn play_label(app: App) -> Signal<String> {
    Signal::derive(move || if app.playing.get() { "Pause" } else { "Play" }.to_owned())
}

#[component]
pub fn MiniPlayer() -> impl IntoView {
    let app = use_app();
    let track = current_track(app);
    let progress = move || {
        app.player.with(|now| {
            let length = now.duration_ms.unwrap_or(0).max(1);
            format!(
                "{}%",
                (now.position_ms as f64 / length as f64 * 100.0).min(100.0)
            )
        })
    };
    move || {
        track.get().map(|track| {
            let artist = artist_name(&track);
            let is_online = track.is_online();
            view! {
                <section class="mini" class:online=is_online aria-label="Player">
                    <div class="mini-progress" style:width=progress></div>
                    {is_online.then(|| view! { <VideoSlot class="phone-only" /> })}
                    <button
                        class="mini-main"
                        aria-label="Open player"
                        on:click=move |_| app.player_open.set(true)
                    >
                        <Picture artwork=track.artwork />
                        <span class="song-text">
                            <span class="song-title" dir="auto">{track.title}</span>
                            <span class="song-artist" dir="auto">{artist}</span>
                        </span>
                    </button>
                    <IconButton
                        class="mini-previous"
                        icon=Icon::Previous
                        label="Previous"
                        on_press=move || app.control(PlayerCommand::Previous)
                    />
                    <IconButton
                        class="accent"
                        icon=play_icon(app)
                        label=play_label(app)
                        on_press=move || app.play_or_pause()
                    />
                    <IconButton
                        icon=Icon::Next
                        label="Next"
                        on_press=move || app.control(PlayerCommand::Next)
                    />
                    <IconButton
                        class="mini-close"
                        icon=Icon::Close
                        label="Stop and close"
                        on_press=move || app.control(PlayerCommand::Stop)
                    />
                </section>
            }
        })
    }
}

#[component]
pub fn PlayerScreen() -> impl IntoView {
    let app = use_app();
    let track = current_track(app);
    // Online the list fills itself, so it is worth seeing.
    let queue_open = RwSignal::new(app.online.is_active.get_untracked());
    let screen = NodeRef::<html::Div>::new();
    Effect::new(move || {
        if let Some(screen) = screen.get() {
            // Keyboard and screen reader users continue here.
            let _ = screen.focus();
        }
    });
    let shuffled = Memo::new(move |_| app.player.with(|now| now.shuffle));
    let is_online = app.online.is_active;
    let place = move || {
        app.player
            .with(|now| format!("{} / {}", now.place + 1, now.queue_length))
    };
    view! {
        <div
            class="player"
            class:online=is_online
            class:with-queue=queue_open
            role="dialog"
            aria-modal="true"
            aria-label="Player"
            tabindex="-1"
            node_ref=screen
        >
            <header class="player-top">
                <IconButton
                    icon=Icon::Down
                    label="Close player"
                    on_press=move || app.player_open.set(false)
                />
                <span class="player-place">{place}</span>
                // YouTube's player has a menu of its own for the speed.
                <Show when=move || !is_online.get()>
                    <IconButton
                        icon=Icon::Effects
                        label="Speed and pitch"
                        on_press=move || app.open_effects()
                    />
                </Show>
                <IconButton
                    icon=Icon::Queue
                    label="Up next"
                    active=queue_open
                    on_press=move || queue_open.update(|open| *open = !*open)
                />
            </header>
            <div class="player-body">
                <div class="player-main">
                    {move || {
                        track.get().map(|track| {
                            let artist = artist_name(&track);
                            view! {
                                {if track.is_online() {
                                    view! { <VideoSlot /> }.into_any()
                                } else {
                                    view! {
                                        <div class="cover" class:glowing=app.playing>
                                            <Picture artwork=track.artwork />
                                        </div>
                                    }
                                        .into_any()
                                }}
                                <div class="player-text">
                                    <h2 dir="auto">{track.title}</h2>
                                    <p dir="auto">{artist}</p>
                                </div>
                            }
                        })
                    }}
                    <div class="controls">
                        <Progress />
                        <div class="buttons">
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
                                class="big"
                                icon=Icon::Previous
                                label="Previous"
                                on_press=move || app.control(PlayerCommand::Previous)
                            />
                            <IconButton
                                class="play"
                                icon=play_icon(app)
                                label=play_label(app)
                                on_press=move || app.play_or_pause()
                            />
                            <IconButton
                                class="big"
                                icon=Icon::Next
                                label="Next"
                                on_press=move || app.control(PlayerCommand::Next)
                            />
                            <FavoriteButton
                                app
                                is_favorite=Signal::derive(move || {
                                    app.current.get().is_some_and(|key| app.is_favorite(&key))
                                })
                                on_press=move || {
                                    if let Some(track) = track.get_untracked() {
                                        app.toggle_favorite(track);
                                    }
                                }
                            />
                        </div>
                    </div>
                </div>
                <Show when=move || queue_open.get()>
                    <Queue />
                </Show>
            </div>
        </div>
    }
}

#[component]
fn Progress() -> impl IntoView {
    let app = use_app();
    // Where the user is dragging to, so that playback does not pull the slider back.
    let dragged = RwSignal::new(None::<f64>);
    let length = Memo::new(move |_| app.player.with(|now| now.duration_ms));
    let position = Signal::derive(move || {
        dragged
            .get()
            .unwrap_or_else(|| app.player.with(|now| now.position_ms as f64))
    });
    let time = Signal::derive(move || clock(position.get() as u64));
    view! {
        <div class="progress">
            <Slider
                label="Position"
                value=position
                min=0.0
                max=Signal::derive(move || length.get().unwrap_or(0).max(1) as f64)
                step=100.0
                description=time
                on_move=move |to| dragged.set(Some(to))
                on_set=move |to| {
                    app.player.update(|now| now.position_ms = to as u64);
                    dragged.set(None);
                    app.control(PlayerCommand::Seek(to as u64));
                }
            />
            <div class="times">
                <span>{time}</span>
                <span>{move || length.get().map_or("--:--".to_owned(), clock)}</span>
            </div>
        </div>
    }
}

#[component]
fn Queue() -> impl IntoView {
    let app = use_app();
    let place = Memo::new(move |_| app.player.with(|now| now.place));
    let row = move |index: usize, entry: QueueEntry| {
        let on_choose = move || app.control(PlayerCommand::JumpTo(entry.index));
        view! { <SongRow app song=entry.track is_current=move || place.get() == index on_choose /> }
            .into_any()
    };
    view! {
        <section class="queue" aria-label="Up next">
            <h2>"Up next"</h2>
            <VirtualList
                items=app.queue
                key=|entry: &QueueEntry| format!("{} {}", entry.index, entry.track.key())
                row
                first=place.get_untracked().saturating_sub(1)
            />
        </section>
    }
}
