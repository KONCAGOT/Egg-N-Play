fn main() {
    // The page may call one command. Without this list, every window could call it.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&["api"]))).expect("tauri build");
}
