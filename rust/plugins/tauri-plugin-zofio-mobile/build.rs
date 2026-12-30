fn main() {
    // No commands: only ZOFIO's Rust code uses this plugin, never the window.
    tauri_plugin::Builder::new(&[])
        .android_path("android")
        .build();
}
