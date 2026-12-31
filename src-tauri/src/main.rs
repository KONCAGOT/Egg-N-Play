#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod api;
mod app;
mod i18n;
mod settings;
mod sound;
#[cfg(any(windows, test))]
mod start;
mod update;
#[cfg(feature = "test-hooks")]
mod testhost;
mod win;
use std::{path::PathBuf, sync::Arc, time::Instant};
use tauri::{Manager, RunEvent};

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(String::as_str) == Some("--shortcut-id") { std::process::exit(i32::from(win::name_shortcuts(&args[2..]).is_err())); }
    }
    // The uninstaller asks for it, after two questions to the person.
    if let (Some("--remove-farm"), Some(root)) = (std::env::args().nth(1).as_deref(), std::env::args_os().nth(2)) { std::process::exit(i32::from(tauri::async_runtime::block_on(settings::remove_farm(&PathBuf::from(root))).is_err())); }
    let started = Instant::now(); win::init();
    let built = tauri::Builder::default()
        // First, so that a second copy ends before it does anything else.
        .plugin(tauri_plugin_single_instance::init(|h, _, _| if let Some(a) = h.try_state::<Arc<app::App>>() { let a = a.inner().clone(); tauri::async_runtime::spawn(async move { a.show_window(); }); }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![api::api])
        .setup(move |t| {
            let a = app::App::new(t.handle().clone(), started); t.manage(a.clone());
            #[cfg(windows)]
            splash(&a);
            tauri::async_runtime::spawn(async move {
                if let Some(root) = a.settings().root.map(PathBuf::from).filter(|r| r.exists()) {
                    if let Err(e) = a.open_farm(&root).await { a.close_splash(); a.say(a.texts().item("errors.badFolder", 0), &format!("{}\n{e}", root.display())).await; }
                }
                let h = a.handle.clone();
                let _ = h.run_on_main_thread(move || { let _ = a.make_tray(); if let Err(e) = a.create_window() { a.window_failed(&e); } a.guard_shutdown(); a.watch_updates();
                    #[cfg(feature = "test-hooks")]
                    testhost::listen(a.clone()); });
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    match built {
        // The app lives in the tray, so it does not end when its window does.
        Ok(t) => t.run(|h, e| if let RunEvent::ExitRequested { api, code: None, .. } = e { if h.try_state::<Arc<app::App>>().is_some_and(|a| !a.is_quitting()) { api.prevent_exit(); } }),
        Err(e) => { eprintln!("{e}"); std::process::exit(1); }
    }
}
#[cfg(windows)]
fn splash(a: &Arc<app::App>) {
    let card: &[u8] = if a.settings().lang == "es-PE" { include_bytes!("../../assets/inicio-fondo-es-PE.png") } else { include_bytes!("../../assets/inicio-fondo.png") };
    let Some(card) = start::card(card) else { return };
    let meta = include_str!("../../assets/inicio.json"); let still = !a.settings().animate_logo || win::reduced_motion();
    let hatch = app::sequence(meta, "hatch"); let dance = app::sequence(meta, "dance"); let from = hatch.len(); let steps = if still { vec![(0, 1000)] } else { hatch.into_iter().chain(dance).collect() };
    let h = win::splash(win::Splash { card, still, steps, loop_from: if still { 0 } else { from } });
    a.set_splash(Box::new(move || h.close()));
}
