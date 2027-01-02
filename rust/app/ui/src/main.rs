//! ZOFIO's screens. They only show state and send requests: `zofio-app` does the work.

mod account;
mod app;
mod bridge;
mod color;
mod home;
mod icon;
mod online;
mod pages;
mod parts;
mod player;
mod radio;
mod search;
mod settings;
mod sheet;
mod shell;
mod stage;
mod swipe;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(shell::Shell);
}
