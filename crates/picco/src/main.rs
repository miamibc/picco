#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod app;
mod backdrop;
mod cli;
mod collage_view;
mod color_filter;
mod effect_previews;
mod export_view;
mod filmstrip;
mod folder_manager;
mod full_paths;
mod grid;
mod icons;
mod info;
mod logo;
mod nav;
mod player;
mod plugins_view;
mod single;
mod slideshow;
mod star;
mod system_theme;
#[cfg(test)]
mod tests;
mod theme;
mod thumbs;
mod toast;
mod tools;
mod updates;
mod viewer;
mod watch;

use std::io::Write;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let words: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let args = match cli::read(&words) {
        cli::Asked::Window(paths) => paths,
        asked => std::process::exit(answer(asked)),
    };
    // Folders given on the command line are watched in addition to saved
    // ones. A photo given there ("Open with Picco") opens in the viewer; its
    // folder is shown, but not kept, unless it is in the library already.
    // One Picco at a time: a later start hands its photos and folders to
    // the Picco that runs and quits.
    let first = match single::start() {
        single::Start::First(first) => Some(first),
        single::Start::Second(inbox) if single::hand_over(&inbox, &args) => return Ok(()),
        _ => None,
    };
    let (files, extra_folders): (Vec<PathBuf>, Vec<PathBuf>) = args.into_iter().partition(|path| path.is_file());

    // The window comes back at the size it was closed at.
    let settings = picco_core::config::load_settings();
    picco_core::plugins::set(picco_core::config::load_plugins());
    picco_core::update::clean_up();
    // The interface speaks the chosen language, else the system's.
    i18n::set_language(settings.get("language").map(String::as_str).filter(|l| *l != "auto"));
    let number = |key: &str, default: f32| settings.get(key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(default);
    let size = [number("window_width", 1200.0).max(640.0), number("window_height", 800.0).max(400.0)];
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Picco")
            .with_icon(logo::icon())
            .with_inner_size(size)
            .with_min_inner_size([640.0, 400.0])
            .with_maximized(settings.get("maximized").is_some_and(|v| v == "true")),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Picco",
        options,
        Box::new(|cc| {
            let watched = app::PiccoApp::startup_folders(extra_folders);
            let mut app = app::PiccoApp::new(&cc.egui_ctx, watched, true);
            app.open_files(&cc.egui_ctx, files);
            if let Some(first) = first {
                app.listen(first.listen(cc.egui_ctx.clone()));
            }
            Ok(Box::new(app))
        }),
    );
    updates::restart();
    result
}

/// Does what needs no window; returns the exit code.
fn answer(asked: cli::Asked) -> i32 {
    #[cfg(windows)]
    speak_to_the_console();
    // Not `print!`, which panics when the reader (`| head`) is gone.
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    match asked {
        cli::Asked::Window(_) => 0,
        cli::Asked::Run(command, words) => {
            picco_core::plugins::set(picco_core::config::load_plugins());
            // Printed in large pieces: a list of a whole library has many lines.
            let mut out = std::io::BufWriter::new(out);
            let code = cli::run(command, &words, &mut out, &mut err);
            let _ = out.flush();
            code
        }
        cli::Asked::Print(text) => {
            let _ = write!(out, "{text}");
            0
        }
        cli::Asked::Wrong(message) => {
            let _ = writeln!(err, "picco: {message}\nTry: picco --help");
            2
        }
    }
}

/// A windowed program on Windows has no console of its own: what it prints
/// goes to the one it was started from. Output sent to a file stays there.
#[cfg(windows)]
fn speak_to_the_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: takes a constant, returns whether it worked; without a console
    // there is nobody to read.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
