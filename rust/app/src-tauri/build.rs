fn main() {
    // Tauri refuses to compile without the folder that Trunk builds the screens into, but
    // tests and lints do not need the screens themselves.
    std::fs::create_dir_all("../ui/dist").expect("the folder for the screens can be created");
    tauri_build::build();
}
