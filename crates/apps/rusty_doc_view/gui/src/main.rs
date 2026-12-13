// Suppress the extra console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(e) = doc_view_gui_lib::run() {
        eprintln!("doc-view-gui: {e}");
        std::process::exit(1);
    }
}
