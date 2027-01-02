//! Pieces that several screens use.

use std::sync::Arc;
use std::time::Duration;

use leptos::{ev, html, prelude::*};
use zofio_core::{Artwork, Track, library};

use crate::app::{Songs, use_app};
use crate::bridge;
use crate::icon::{Glyph, Icon, IconButton};
use crate::sheet::{Sheet, Spot};

/// Height of a row in a [`VirtualList`] at normal text size. Must match `--row` in
/// `style.css`.
const ROW_HEIGHT: f64 = 66.0;
/// Rows drawn above and below the visible part, so that fast scrolling shows no gaps.
const EXTRA_ROWS: usize = 8;
/// Rows come in one after the other when a list opens, for this long.
const ENTRANCE: Duration = Duration::from_millis(900);
/// Shorter lists need no A-Z bar.
const LETTERS_FROM: usize = 30;
/// Picture servers refuse when they are asked for many pictures at once. Waits this long
/// before asking again, then twice as long, and so on.
const ASK_AGAIN: u64 = 700;
const MOST_TRIES: u32 = 4;
pub const UNKNOWN_ARTIST: &str = "Unknown artist";

pub fn artist_name(track: &Track) -> String {
    track.artist.clone().unwrap_or(UNKNOWN_ARTIST.to_owned())
}

/// What to show for a song or a station without a picture.
pub fn icon_of(track: &Track) -> Icon {
    if track.is_station() {
        Icon::Radio
    } else {
        Icon::Note
    }
}

/// `3:05`, or `1:02:03` from an hour on.
pub fn clock(millis: u64) -> String {
    let seconds = millis / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// `1 song`, `2 songs`.
pub fn count(number: usize, thing: &str) -> String {
    format!("{number} {thing}{}", if number == 1 { "" } else { "s" })
}

/// A cover, or an icon where there is none or it cannot be loaded.
#[component]
pub fn Picture(
    artwork: Option<Artwork>,
    #[prop(default = Icon::Note)] fallback: Icon,
    /// About how many pixels wide it should be.
    #[prop(default = 226)]
    size: u32,
) -> impl IntoView {
    let address = artwork.and_then(|artwork| bridge::picture(&artwork, size));
    let attempt = RwSignal::new(Some(0));
    let has_loaded = RwSignal::new(false);
    let failed = move |_| {
        let Some(number) = attempt.get_untracked() else {
            return;
        };
        attempt.set(None);
        if number < MOST_TRIES {
            let wait = (ASK_AGAIN << number) as f64 * (1.0 + js_sys::Math::random());
            set_timeout(
                move || {
                    let _ = attempt.try_set(Some(number + 1));
                },
                Duration::from_millis(wait as u64),
            );
        }
    };
    view! {
        <span class="picture">
            <Glyph icon=fallback />
            {move || {
                let address = address.clone().filter(|_| attempt.get().is_some())?;
                Some(
                    view! {
                        <img
                            src=address
                            alt=""
                            loading="lazy"
                            referrerpolicy="no-referrer"
                            decoding="async"
                            draggable="false"
                            class:loaded=has_loaded
                            on:load=move |_| has_loaded.set(true)
                            on:error=failed
                        />
                    },
                )
            }}
        </span>
    }
}

/// The top of a page that was opened from another one.
#[component]
pub fn TopBar(
    #[prop(into)] title: Signal<String>,
    /// Whether the title is shown. It waits for the large one on the page to scroll away.
    #[prop(default = Signal::stored(true), into)]
    has_title: Signal<bool>,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    let app = use_app();
    view! {
        <header class="top-bar" class:solid=has_title>
            <IconButton icon=Icon::Back label="Back" on_press=move || app.go_back() />
            <h1 dir="auto">{title}</h1>
            {children.map(|children| children())}
        </header>
    }
}

#[component]
pub fn SearchBox(query: RwSignal<String>, label: &'static str) -> impl IntoView {
    view! {
        <div class="search">
            <Glyph icon=Icon::Search />
            <input
                type="search"
                placeholder=label
                aria-label=label
                autocomplete="off"
                spellcheck="false"
                enterkeyhint="search"
                bind:value=query
                on:keydown:target=move |event| {
                    // The results are there already. Without this, a phone's keyboard hides them.
                    if event.key() == "Enter" {
                        let _ = event.target().blur();
                    }
                }
            />
            <Show when=move || !query.get().is_empty()>
                <IconButton
                    icon=Icon::Close
                    label="Clear search"
                    on_press=move || query.set(String::new())
                />
            </Show>
        </div>
    }
}

/// What a list says when it is empty.
#[component]
pub fn Empty(icon: Icon, #[prop(into)] text: Signal<String>) -> impl IntoView {
    view! {
        <div class="empty">
            <Glyph icon />
            <p>{text}</p>
        </div>
    }
}

/// Shown when something from the internet will not come.
#[component]
pub fn Missing(reason: String, on_retry: impl Fn() + 'static) -> impl IntoView {
    view! {
        <div class="empty">
            <Glyph icon=Icon::Radio />
            <p>{reason}</p>
            <button class="button" on:click=move |_| on_retry()>
                <Glyph icon=Icon::Refresh />
                "Try again"
            </button>
        </div>
    }
}

/// Grey rows while a list is on its way.
#[component]
pub fn WaitingRows(#[prop(default = 9)] rows: usize) -> impl IntoView {
    let rows = (0..rows).map(|_| view! { <div class="ghost-row"></div> });
    view! { <div class="ghosts" aria-label="Loading">{rows.collect_view()}</div> }
}

/// Shown instead of an empty library, with a way to fill it.
#[component]
pub fn NoSongs() -> impl IntoView {
    let app = use_app();
    let text = move || {
        app.library.with(|library| {
            if library.needs_permission {
                "To list your songs, ZOFIO needs to see the music on this phone.".to_owned()
            } else if library.scanning {
                "Looking for songs…".to_owned()
            } else if !library.tracks.is_empty() {
                "Your settings hide every song. Check the minimum length and hidden folders."
                    .to_owned()
            } else if app.is_phone.get() {
                "No songs yet. Music that you copy or download to this phone appears here."
                    .to_owned()
            } else if let Some(folder) = &library.main_folder {
                format!("No songs yet. ZOFIO looks in {folder}, and in any folder you add.")
            } else {
                "No songs yet. Add a folder with music to begin.".to_owned()
            }
        })
    };
    view! {
        <Show when=move || app.started.get()>
            <div class="empty">
                <Glyph icon=Icon::Note />
                <p>{text}</p>
                <AddSongs />
            </div>
        </Show>
    }
}

/// The button that gives the app more songs. Phones only need permission, once.
#[component]
pub fn AddSongs() -> impl IntoView {
    let app = use_app();
    let needs_permission = move || app.library.with(|library| library.needs_permission);
    view! {
        <Show when=move || !app.is_phone.get()>
            <button class="button" on:click=move |_| app.add_folder()>
                <Glyph icon=Icon::Add />
                "Add folder"
            </button>
        </Show>
        <Show when=needs_permission>
            <button class="button" on:click=move |_| app.ask_for_songs()>
                <Glyph icon=Icon::Note />
                "Allow access to music"
            </button>
        </Show>
    }
}

/// A list that draws only the rows on screen, so that long libraries stay fast.
///
/// `key` must change whenever a row's content does.
#[component]
pub fn VirtualList<T: Clone + Send + Sync + 'static>(
    #[prop(into)] items: Signal<Arc<Vec<T>>>,
    key: impl Fn(&T) -> String + Clone + Send + Sync + 'static,
    row: impl Fn(usize, T) -> AnyView + Clone + Send + Sync + 'static,
    /// Row to begin at.
    #[prop(optional)]
    first: usize,
    /// Position of each letter, for the A-Z bar.
    #[prop(optional, into)]
    letters: Option<Signal<Vec<(char, usize)>>>,
    /// The list goes back to the top when this changes.
    #[prop(optional, into)]
    query: Signal<String>,
    /// Scrolls together with the rows, above them.
    #[prop(optional, into)]
    above: Option<ViewFn>,
    /// Is told how far the list has been scrolled.
    #[prop(optional)]
    scrolled: Option<RwSignal<f64>>,
) -> impl IntoView {
    let app = use_app();
    let area = NodeRef::<html::Div>::new();
    let head = NodeRef::<html::Div>::new();
    let top = RwSignal::new(0.0);
    let height = RwSignal::new(0.0);
    let is_new = RwSignal::new(true);
    set_timeout(
        move || {
            let _ = is_new.try_set(false);
        },
        ENTRANCE,
    );
    let row_height =
        Memo::new(move |_| ROW_HEIGHT * f64::from(app.settings.with(|s| s.font_scale)));
    let head_height = move || {
        let head = head.get_untracked();
        head.map_or(0.0, |head| f64::from(head.offset_height()))
    };
    let measure = move || {
        if let Some(area) = area.get_untracked() {
            let scroll = f64::from(area.scroll_top());
            top.set((scroll - head_height()).max(0.0));
            height.set(f64::from(area.client_height()));
            if let Some(scrolled) = scrolled {
                scrolled.set(scroll);
            }
        }
    };
    let scroll_to = move |index: usize| {
        if let Some(area) = area.get_untracked() {
            let rows = index as f64 * row_height.get_untracked();
            let above = if index == 0 { 0.0 } else { head_height() };
            area.set_scroll_top((above + rows) as i32);
            measure();
        }
    };
    Effect::new(move || {
        if area.get().is_some() {
            // The list has its height only after it has been laid out.
            request_animation_frame(move || scroll_to(first));
        }
    });
    Effect::watch(move || query.get(), move |_, _, _| scroll_to(0), false);
    let resize = window_event_listener(ev::resize, move |_| measure());
    on_cleanup(move || resize.remove());

    let shown = Memo::new(move |_| {
        let (row, total) = (row_height.get(), items.with(|items| items.len()));
        let begin = (top.get() / row) as usize;
        let end = ((top.get() + height.get()) / row).ceil() as usize;
        let begin = begin.saturating_sub(EXTRA_ROWS).min(total);
        (begin, (end + EXTRA_ROWS).min(total))
    });
    let rows = move || {
        let (begin, end) = shown.get();
        items.with(|items| {
            let end = end.min(items.len());
            (begin.min(end)..end)
                .map(|index| (index, items[index].clone()))
                .collect::<Vec<_>>()
        })
    };
    view! {
        <div class="virtual">
            <div class="virtual-area scroll" node_ref=area on:scroll=move |_| measure()>
                {above.map(|above| view! { <div node_ref=head>{above.run()}</div> })}
                <div
                    class="virtual-rows"
                    class:entering=is_new
                    role="list"
                    style:height=move || {
                        format!("{}px", items.with(|items| items.len()) as f64 * row_height.get())
                    }
                >
                    <For
                        each=rows
                        key=move |(index, item)| (*index, key(item))
                        children=move |(index, item)| {
                            view! {
                                <div
                                    class="virtual-row"
                                    role="listitem"
                                    style=("--turn", index.saturating_sub(first).min(12).to_string())
                                    style:top=move || {
                                        format!("{}px", index as f64 * row_height.get())
                                    }
                                >
                                    {row(index, item)}
                                </div>
                            }
                        }
                    />
                </div>
            </div>
            {letters
                .map(|letters| {
                    let current = Memo::new(move |_| {
                        let first = (top.get() / row_height.get()).round() as usize;
                        letters
                            .with(|letters| {
                                Some(letters.iter().take_while(|(_, at)| *at <= first).last()?.0)
                            })
                    });
                    let is_long = move || items.with(|items| items.len()) >= LETTERS_FROM;
                    view! {
                        <Show when=is_long>
                            <LetterBar letters current on_choose=scroll_to />
                        </Show>
                    }
                })}
        </div>
    }
}

/// The A-Z bar. It works by clicking a letter or by sliding a finger along it.
#[component]
fn LetterBar(
    letters: Signal<Vec<(char, usize)>>,
    current: Memo<Option<char>>,
    on_choose: impl Fn(usize) + Copy + 'static,
) -> impl IntoView {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ#";
    let bar = NodeRef::<html::Div>::new();
    let position = move |letter: char| {
        letters.with(|letters| Some(letters.iter().find(|(l, _)| *l == letter)?.1))
    };
    let choose_at = move |event: ev::PointerEvent| {
        let Some(bar) = bar.get_untracked() else {
            return;
        };
        let area = bar.get_bounding_client_rect();
        let part = (f64::from(event.client_y()) - area.top()) / area.height();
        let index = (part.clamp(0.0, 0.999) * LETTERS.len() as f64) as usize;
        let letter = LETTERS.chars().nth(index);
        if let Some(position) = letter.and_then(|letter| untrack(|| position(letter))) {
            on_choose(position);
        }
    };
    view! {
        <div
            class="letters"
            node_ref=bar
            on:pointerdown=move |event| {
                if let Some(bar) = bar.get_untracked() {
                    // Keeps following the finger when it leaves the bar.
                    let _ = bar.set_pointer_capture(event.pointer_id());
                }
                choose_at(event);
            }
            on:pointermove=move |event| {
                if event.buttons() != 0 {
                    choose_at(event);
                }
            }
        >
            {LETTERS
                .chars()
                .map(|letter| {
                    view! {
                        <button
                            tabindex="-1"
                            class:current=move || current.get() == Some(letter)
                            disabled=move || position(letter).is_none()
                            aria-label=format!("Go to {letter}")
                            // For screen readers, which click without a pointer.
                            on:click=move |event| {
                                if event.detail() == 0
                                    && let Some(position) = untrack(|| position(letter))
                                {
                                    on_choose(position);
                                }
                            }
                        >
                            {letter}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// Songs that can be played. Playing one queues the whole list.
#[component]
pub fn SongList(
    #[prop(into)] songs: Signal<Songs>,
    /// Shows the A-Z bar. The songs must be sorted by title.
    #[prop(optional)]
    letters: bool,
    /// What was searched for to get these songs.
    #[prop(optional, into)]
    query: Signal<String>,
    /// Queues only the chosen song. Online, similar ones follow by themselves.
    #[prop(optional)]
    alone: bool,
    /// The playlist that these songs are in.
    #[prop(optional)]
    playlist: Option<i64>,
    #[prop(optional, into)] above: Option<ViewFn>,
    #[prop(optional)] scrolled: Option<RwSignal<f64>>,
) -> impl IntoView {
    let app = use_app();
    let positions = letters.then(|| {
        Signal::derive(move || {
            songs.with(|songs| library::letter_positions(&songs.iter().collect::<Vec<_>>()))
        })
    });
    let row = move |index: usize, song: Track| {
        let key = song.key();
        let on_choose = move || {
            let songs = songs.get_untracked();
            match songs.get(index) {
                Some(song) if alone => {
                    app.remember_search();
                    app.choose(std::slice::from_ref(song), 0);
                }
                _ => app.choose(&songs, index),
            }
        };
        let spot = playlist.map_or(Spot::List, |list| Spot::Playlist(list, index));
        let is_current = move || app.current.get() == Some(key.clone());
        view! { <SongRow song spot is_current on_choose /> }.into_any()
    };
    let key = |song: &Track| {
        format!(
            "{} {} {:?} {:?} {:?}",
            song.key(),
            song.title,
            song.artist,
            song.artwork,
            song.duration_ms
        )
    };
    let scrolled = scrolled.unwrap_or_else(|| RwSignal::new(0.0));
    let above = above.unwrap_or_else(|| ViewFn::from(|| ()));
    match positions {
        Some(letters) => {
            view! { <VirtualList items=songs key row letters query above scrolled /> }.into_any()
        }
        None => view! { <VirtualList items=songs key row query above scrolled /> }.into_any(),
    }
}

#[component]
pub fn SongRow(
    song: Track,
    /// Where the row is, for its menu.
    spot: Spot,
    is_current: impl Fn() -> bool + Send + Sync + 'static,
    on_choose: impl Fn() + 'static,
) -> impl IntoView {
    let app = use_app();
    let is_current = Memo::new(move |_| is_current());
    let key = song.key();
    let is_favorite = Memo::new(move |_| app.is_favorite(&key));
    let artist = artist_name(&song);
    let on_this_device = !song.is_online() && !song.is_station();
    let menu = {
        let song = song.clone();
        move || {
            let song = song.clone();
            app.sheet.set(Some(Sheet::Song { song, spot }));
        }
    };
    let open_menu = menu.clone();
    view! {
        <div
            class="song"
            class:current=is_current
            // A long touch, or the right mouse button.
            on:contextmenu=move |event| {
                event.prevent_default();
                menu();
            }
        >
            <button
                class="song-main"
                aria-current=move || is_current.get().then_some("true")
                on:click=move |_| on_choose()
            >
                <span class="song-cover">
                    <Picture fallback=icon_of(&song) artwork=song.artwork />
                    <Show when=move || is_current.get()>
                        <Playing />
                    </Show>
                </span>
                <span class="song-text">
                    <span class="song-title" dir="auto">
                        {song.title}
                    </span>
                    <span class="song-artist" dir="auto">
                        {artist}
                    </span>
                </span>
                <Show when=move || is_favorite.get()>
                    <span class="song-mark">
                        <Glyph icon=Icon::Heart />
                    </span>
                </Show>
                <span class="song-time" class:here=on_this_device>
                    {song.duration_ms.map(clock)}
                </span>
            </button>
            <IconButton class="song-more" icon=Icon::More label="More" on_press=open_menu />
        </div>
    }
}

/// Bars that move with the music.
#[component]
pub fn Playing() -> impl IntoView {
    let app = use_app();
    view! {
        <span class="bars" class:still=move || !app.playing.get() aria-hidden="true">
            <i></i>
            <i></i>
            <i></i>
            <i></i>
        </span>
    }
}

#[component]
pub fn FavoriteButton(track: Memo<Option<Track>>) -> impl IntoView {
    let app = use_app();
    let is_favorite = Memo::new(move |_| {
        track.with(|track| {
            track
                .as_ref()
                .is_some_and(|track| app.is_favorite(&track.key()))
        })
    });
    view! {
        <IconButton
            class="favorite"
            active=is_favorite
            icon=Signal::derive(move || {
                if is_favorite.get() { Icon::Heart } else { Icon::HeartOutline }
            })
            label=Signal::derive(move || {
                let text = if is_favorite.get() {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                };
                text.to_owned()
            })
            on_press=move || {
                if let Some(track) = track.get_untracked() {
                    app.toggle_favorite(track);
                }
            }
        />
    }
}

/// A slider with its filled part coloured.
#[component]
pub fn Slider(
    label: &'static str,
    #[prop(into)] value: Signal<f64>,
    min: f64,
    #[prop(into)] max: Signal<f64>,
    step: f64,
    /// While dragging.
    on_move: impl Fn(f64) + 'static,
    /// When let go.
    on_set: impl Fn(f64) + 'static,
    #[prop(optional, into)] description: Signal<String>,
) -> impl IntoView {
    let filled = move || {
        let range = (max.get() - min).max(f64::EPSILON);
        format!(
            "{}%",
            ((value.get() - min) / range * 100.0).clamp(0.0, 100.0)
        )
    };
    let read = |text: String| text.parse::<f64>().unwrap_or_default();
    view! {
        <input
            type="range"
            class="slider"
            aria-label=label
            aria-valuetext=description
            min=min
            max=max
            step=step
            prop:value=value
            style=("--filled", filled)
            on:input:target=move |event| on_move(read(event.target().value()))
            on:change:target=move |event| on_set(read(event.target().value()))
        />
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_counts_are_readable() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(185_999), "3:05");
        assert_eq!(clock(3_723_000), "1:02:03");
        assert_eq!(count(1, "song"), "1 song");
        assert_eq!(count(0, "song"), "0 songs");
    }
}
