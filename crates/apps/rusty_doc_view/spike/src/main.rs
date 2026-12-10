//! THROWAWAY spike for card #1591. One window, one remote URL, no Tauri
//! capability (there is no `capabilities/` directory, so the page can call
//! nothing). Every navigation and page load is logged to stderr: that log is
//! the evidence for the UUID-vs-short-id and redirect questions.
//!
//! Usage: doc-view-spike <claude link>
//! The window keeps its cookies in the default WebView2 profile, so a second
//! run shows whether the session survives a restart.

use tauri::{WebviewUrl, WebviewWindowBuilder};

fn main() {
    let link = std::env::args().nth(1).expect("usage: doc-view-spike <claude link>");
    let url: tauri::Url = link.parse().expect("argument is not a URL");
    tauri::Builder::default()
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "doc", WebviewUrl::External(url.clone()))
                .title("doc-view spike")
                .inner_size(1100.0, 800.0)
                .on_navigation(|u| {
                    eprintln!("[nav] {u}");
                    true
                })
                .on_page_load(|_, payload| {
                    eprintln!("[load] {:?} {}", payload.event(), payload.url());
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("tauri run failed");
}
