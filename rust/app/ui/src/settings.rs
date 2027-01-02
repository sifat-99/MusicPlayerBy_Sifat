//! Settings, and speed and pitch.

use leptos::prelude::*;
use zofio_core::ipc::{OutsidePage, PlayerCommand};
use zofio_core::settings::{MAX_FONT_SCALE, MIN_FONT_SCALE};
use zofio_core::{folder, library};

use crate::account::AccountPanel;
use crate::app::{Page, use_app};
use crate::color;
use crate::icon::{Glyph, Icon, IconButton};
use crate::parts::{AddSongs, Slider, TopBar};

#[component]
pub fn SettingsPage() -> impl IntoView {
    let app = use_app();
    let adding_hidden = RwSignal::new(false);
    let scanning = move || app.library.with(|library| library.scanning);
    let folders = move || {
        app.library.with(|library| {
            library
                .main_folder
                .clone()
                .into_iter()
                .map(|path| view! { <FolderLine path note="Always included" /> })
                .collect_view()
        })
    };
    let added = move || {
        let paths = app.settings.with(|settings| settings.music_paths.clone());
        paths
            .into_iter()
            .map(|path| {
                let on_remove = {
                    let path = path.clone();
                    Box::new(move || {
                        app.change_settings(|s| s.music_paths.retain(|other| *other != path));
                    })
                };
                view! { <FolderLine path on_remove /> }
            })
            .collect_view()
    };
    let hidden = move || {
        let paths = app.settings.with(|settings| settings.ignored_paths.clone());
        paths
            .into_iter()
            .map(|path| {
                let on_remove = {
                    let path = path.clone();
                    Box::new(move || {
                        app.change_settings(|s| s.ignored_paths.retain(|other| *other != path));
                    })
                };
                view! { <FolderLine path on_remove /> }
            })
            .collect_view()
    };
    // Folders with songs that could be hidden.
    let to_hide = move || {
        app.songs.with(|songs| {
            library::by_folder(&songs.iter().collect::<Vec<_>>())
                .into_keys()
                .map(|path| {
                    let path = path.to_owned();
                    let text = folder::readable(&path);
                    view! {
                        <button
                            class="line choice"
                            on:click=move |_| {
                                adding_hidden.set(false);
                                app.change_settings(|s| s.ignored_paths.push(path.clone()));
                            }
                        >
                            <Glyph icon=Icon::Folder />
                            <span class="line-text">{text}</span>
                        </button>
                    }
                })
                .collect_view()
        })
    };
    view! {
        <TopBar title=Signal::stored("Settings".to_owned()) />
        <div class="scroll settings">
            <h2>"Appearance"</h2>
            <div class="panel">
                <Switch
                    title="Colors from the cover"
                    note="The app changes its colors with every song"
                    is_on=Signal::derive(move || app.settings.with(|s| s.cover_colors))
                    on_change=move |is_on| app.change_settings(|s| s.cover_colors = is_on)
                />
                <Colors />
                <TextSize />
            </div>

            <h2>"YouTube Music"</h2>
            <div class="panel">
                <Switch
                    title="Music videos"
                    note="Lets you search for music videos too. Otherwise there are only songs."
                    is_on=Signal::derive(move || app.settings.with(|s| s.music_videos))
                    on_change=move |is_on| app.change_settings(|s| s.music_videos = is_on)
                />
            </div>

            <h2>"Your YouTube account"</h2>
            <div class="panel">
                <AccountPanel />
            </div>

            <h2>"Music folders"</h2>
            <div class="panel">
                <Show when=move || app.is_phone.get()>
                    <p class="setting">"ZOFIO shows all music on this phone."</p>
                </Show>
                {folders} {added}
                <div class="actions">
                    <AddSongs />
                    <button class="button quiet" disabled=scanning on:click=move |_| app.rescan()>
                        <Glyph icon=Icon::Refresh />
                        {move || if scanning() { "Looking for songs…" } else { "Look for new songs" }}
                    </button>
                </div>
            </div>

            <h2>"Hidden songs"</h2>
            <div class="panel">
                <ShortSongs />
                {hidden}
                <div class="actions">
                    <button
                        class="button quiet"
                        aria-expanded=move || adding_hidden.get().to_string()
                        on:click=move |_| adding_hidden.update(|open| *open = !*open)
                    >
                        <Glyph icon=Icon::Add />
                        "Hide a folder"
                    </button>
                </div>
                <Show when=move || adding_hidden.get()>{to_hide}</Show>
            </div>

            <h2>"Audio"</h2>
            <div class="panel">
                <button
                    class="line choice"
                    on:click=move |_| app.open(Page::Effects)
                >
                    <Glyph icon=Icon::Effects />
                    <span class="line-text">"Speed and pitch"</span>
                    <Glyph icon=Icon::Open />
                </button>
            </div>

            <h2>"About"</h2>
            <div class="panel">
                <p class="line">
                    <Glyph icon=Icon::Waves />
                    <span class="line-text">
                        "ZOFIO " {app.version} <small>"Developed by Sifat"</small>
                    </span>
                    <button
                        class="button quiet"
                        on:click=move |_| app.open_outside(OutsidePage::Project)
                    >
                        "View on GitHub"
                    </button>
                </p>
                <p class="setting">
                    "Online songs come from YouTube and are played by YouTube's own player. "
                    "By playing them you agree to YouTube's terms."
                </p>
                <div class="actions">
                    <button
                        class="button quiet"
                        on:click=move |_| app.open_outside(OutsidePage::YoutubeTerms)
                    >
                        "YouTube's terms"
                    </button>
                    <button
                        class="button quiet"
                        on:click=move |_| app.open_outside(OutsidePage::GooglePrivacy)
                    >
                        "Google's privacy policy"
                    </button>
                </div>
            </div>
        </div>
    }
}

#[component]
fn Switch(
    title: &'static str,
    note: &'static str,
    #[prop(into)] is_on: Signal<bool>,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoView {
    view! {
        <label class="setting switch">
            <span>
                {title} <small>{note}</small>
            </span>
            <input
                type="checkbox"
                role="switch"
                prop:checked=is_on
                on:change:target=move |event| on_change(event.target().checked())
            />
        </label>
    }
}

#[component]
fn FolderLine(
    path: String,
    #[prop(optional)] note: &'static str,
    #[prop(optional)] on_remove: Option<Box<dyn Fn()>>,
) -> impl IntoView {
    let path = folder::readable(&path);
    let label = format!("Remove {path}");
    view! {
        <div class="line">
            <Glyph icon=Icon::Folder />
            <span class="line-text">{path} <small>{note}</small></span>
            {on_remove
                .map(|on_remove| view! { <IconButton icon=Icon::Delete label on_press=on_remove /> })}
        </div>
    }
}

#[component]
fn Colors() -> impl IntoView {
    let app = use_app();
    view! {
        <div class="setting">
            <span>"Color when there is no cover"</span>
            <div class="colors" role="group" aria-label="Color">
                {color::CHOICES
                    .iter()
                    .map(|&(name, value)| {
                        let is_chosen = Memo::new(move |_| {
                            app.settings.with(|settings| settings.accent_color == value)
                        });
                        view! {
                            <button
                                aria-label=name
                                title=name
                                aria-pressed=move || is_chosen.get().to_string()
                                style:background=format!("#{value:06x}")
                                on:click=move |_| app.change_settings(|s| s.accent_color = value)
                            >
                                <Show when=move || is_chosen.get()>
                                    <Glyph icon=Icon::Check />
                                </Show>
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        </div>
    }
}

/// Rounds to steps of 0.05, because sliders and `f32` are not exact.
fn step(value: f64) -> f32 {
    ((value * 20.0).round() / 20.0) as f32
}

#[component]
fn TextSize() -> impl IntoView {
    let app = use_app();
    // Applied when let go: resizing the page while dragging would move the slider.
    let chosen = RwSignal::new(None::<f64>);
    let value = Signal::derive(move || {
        let saved = app.settings.with(|settings| f64::from(settings.font_scale));
        chosen.get().unwrap_or(saved)
    });
    let text = Signal::derive(move || format!("{:.0}%", value.get() * 100.0));
    view! {
        <div class="setting">
            <span>"Text size " <b>{text}</b></span>
            <Slider
                label="Text size"
                value
                min=f64::from(MIN_FONT_SCALE)
                max=f64::from(MAX_FONT_SCALE)
                step=0.05
                description=text
                on_move=move |to| chosen.set(Some(to))
                on_set=move |to| {
                    chosen.set(None);
                    app.change_settings(|settings| settings.font_scale = step(to));
                }
            />
        </div>
    }
}

#[component]
fn ShortSongs() -> impl IntoView {
    let app = use_app();
    let seconds = Memo::new(move |_| app.settings.with(|settings| settings.min_duration_secs));
    view! {
        <label class="setting inline">
            <span>"Hide songs shorter than"</span>
            <input
                type="number"
                inputmode="numeric"
                min="0"
                max="3600"
                prop:value=move || seconds.get().to_string()
                on:change:target=move |event| {
                    let value = event.target().value().parse().unwrap_or(0).min(3600);
                    app.change_settings(|settings| settings.min_duration_secs = value);
                    // Also when the value stays the same, such as after typing "abc".
                    event.target().set_value(&value.to_string());
                }
            />
            <span>"seconds"</span>
        </label>
    }
}

#[component]
pub fn EffectsPage() -> impl IntoView {
    let app = use_app();
    let speed = Signal::derive(move || app.player.with(|now| now.speed));
    let pitch = Signal::derive(move || app.player.with(|now| now.pitch));
    let text = |value: Signal<f64>| Signal::derive(move || format!("{:.2}x", value.get()));
    let set_speed = move |to: f64| app.control(PlayerCommand::Speed(f64::from(step(to))));
    let set_pitch = move |to: f64| app.control(PlayerCommand::Pitch(f64::from(step(to))));
    view! {
        <TopBar title=Signal::stored("Speed and pitch".to_owned()) />
        <div class="scroll settings">
            <div class="panel">
                <div class="setting">
                    <span>"Speed " <b>{text(speed)}</b></span>
                    <Slider
                        label="Speed"
                        value=speed
                        min=0.5
                        max=2.0
                        step=0.05
                        description=text(speed)
                        on_move=set_speed
                        on_set=set_speed
                    />
                </div>
                <div class="setting">
                    <span>"Pitch " <b>{text(pitch)}</b></span>
                    <Slider
                        label="Pitch"
                        value=pitch
                        min=0.5
                        max=2.0
                        step=0.05
                        description=text(pitch)
                        on_move=set_pitch
                        on_set=set_pitch
                    />
                </div>
                <div class="actions">
                    <button
                        class="button"
                        disabled=move || speed.get() == 1.0 && pitch.get() == 1.0
                        on:click=move |_| {
                            set_speed(1.0);
                            set_pitch(1.0);
                        }
                    >
                        "Back to normal"
                    </button>
                </div>
            </div>
        </div>
    }
}
