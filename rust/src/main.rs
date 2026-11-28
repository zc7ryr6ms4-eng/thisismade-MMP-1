//! thisismade MMP-1 (Rust) – Musik-Mediathek-Player für Ubuntu/GNOME in Rust.
//!
//! Rust-Fassung von MMP-1 (GTK4, libadwaita, GStreamer): Mediathek mit bis zu 40 Orten,
//! CDP-2-Display, bit-perfect-Wiedergabe aller GStreamer-Formate, Cover-Suche, CD-Import.

mod app;
mod engine;
mod lcd;
mod library;
mod mpris;
mod net;
mod ripper;
mod ui;
mod util;

use adw::prelude::*;
use gtk::{gio, glib};

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("{} {}", util::APP_NAME, util::VERSION);
        return std::process::ExitCode::SUCCESS;
    }
    if let Err(e) = gst::init() {
        eprintln!("GStreamer konnte nicht gestartet werden: {e}");
        return std::process::ExitCode::FAILURE;
    }
    if args.iter().any(|a| a == "--check") {
        let _ = adw::init();
        return std::process::ExitCode::from(app::check_environment() as u8);
    }
    glib::set_application_name(util::APP_NAME);
    let gapp = adw::Application::builder()
        .application_id(util::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let engine = match engine::Engine::new() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let app = app::App::new(gapp.clone(), engine);
    let a = app.clone();
    gapp.connect_startup(move |_| a.startup());
    let a = app.clone();
    gapp.connect_activate(move |_| a.activate());
    let a = app.clone();
    gapp.connect_open(move |_, files, _| a.open(files));
    let a = app.clone();
    gapp.connect_shutdown(move |_| a.shutdown());
    // eigene Argumente (--check usw.) nicht an GApplication weitergeben
    let rc = gapp.run_with_args(&args.iter().filter(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>());
    let code = app.exit_code.get();
    if rc != glib::ExitCode::SUCCESS {
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::from(code as u8)
}
