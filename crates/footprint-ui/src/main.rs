#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(e) = footprint_ui::run() {
        eprintln!("footprint-ui error: {}", e);
        let _ = slint::quit_event_loop();
        std::process::exit(1);
    }
}
