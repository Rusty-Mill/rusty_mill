//! Tauri wiring: windows and commands over [`Service`]. No rules live here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use doc_view_app::{parse_link, ArtifactId, DocRef};
use serde::Serialize;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::config::load_policy;
use crate::opener::SystemOpener;
use crate::service::Service;
use crate::store::JsonStore;

type Svc = Service<JsonStore, SystemOpener>;

/// Set once the library window closes (the app is quitting): doc windows
/// destroyed after that keep their "open" mark, so they reopen next start.
/// A doc window the user closes while the app runs is forgotten instead.
#[derive(Default)]
struct Quitting(AtomicBool);

/// What the library window shows per doc: ids and titles only.
#[derive(Serialize)]
struct EntryView {
    id: String,
    title: String,
    pinned: bool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn doc_from(id: &str) -> Result<DocRef, String> {
    ArtifactId::try_from(id.to_owned())
        .map(DocRef::Live)
        .map_err(|e| e.to_string())
}

fn doc_id(doc: &DocRef) -> &str {
    match doc {
        DocRef::Live(id) => id.as_str(),
    }
}

#[tauri::command]
fn library_list(svc: State<'_, Svc>) -> Vec<EntryView> {
    svc.library()
        .entries()
        .iter()
        .map(|e| EntryView {
            id: doc_id(&e.doc).to_owned(),
            title: e.title.clone(),
            pinned: e.pinned,
        })
        .collect()
}

// Async on purpose: building a window from a synchronous command deadlocks
// on Windows (found running the shell on Beast, 2026-12-10).
#[tauri::command]
async fn open_link(app: AppHandle, svc: State<'_, Svc>, input: String) -> Result<(), String> {
    let doc = svc.open(&input, now()).map_err(|e| e.to_string())?;
    open_doc_window(&app, &doc)
}

#[tauri::command]
async fn open_doc(app: AppHandle, svc: State<'_, Svc>, id: String) -> Result<(), String> {
    let doc = doc_from(&id)?;
    svc.open(doc.url().map_err(|e| e.to_string())?.as_str(), now())
        .map_err(|e| e.to_string())?;
    open_doc_window(&app, &doc)
}

#[tauri::command]
fn pin(svc: State<'_, Svc>, id: String, pinned: bool) -> Result<(), String> {
    svc.pin(&doc_from(&id)?, pinned).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove(svc: State<'_, Svc>, id: String) -> Result<(), String> {
    svc.remove(&doc_from(&id)?).map_err(|e| e.to_string())
}

/// One window per doc, labelled `doc-<id>` (not in any capability, so the page
/// can call nothing). A second open of the same doc focuses its window.
fn open_doc_window(app: &AppHandle, doc: &DocRef) -> Result<(), String> {
    let label = format!("doc-{}", doc_id(doc));
    if let Some(w) = app.get_webview_window(&label) {
        w.set_focus().map_err(|e| e.to_string())?;
        // The row may have been removed and re-added while this window stayed
        // open, which resets its mark; the close listener is already attached.
        if let Err(e) = app.state::<Svc>().set_open(doc, true) {
            eprintln!("doc-view-gui: save open mark: {e}");
        }
        return Ok(());
    }
    let url = doc.url().map_err(|e| e.to_string())?;
    let (nav_app, win_app, title_app) = (app.clone(), app.clone(), app.clone());
    let (title_doc, nav_doc) = (doc.clone(), doc.clone());
    WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title("Claude Doc")
        .inner_size(1100.0, 800.0)
        // A navigation to a different doc goes to that doc's own window, so a
        // window's label, title and library row always describe the same doc.
        .on_navigation(move |u| {
            if !nav_app.state::<Svc>().navigate(u) {
                return false;
            }
            match parse_link(u.as_str()) {
                Ok(other) if other != nav_doc => {
                    open_link_window(&nav_app, u.clone());
                    false
                }
                _ => true,
            }
        })
        // The page opens links as new windows; route them through the same
        // policy and never create the window (spike #1591: they were swallowed).
        // An allowed destination that is a doc link opens in its own doc
        // window. Built on another thread: creating a window from this
        // callback would deadlock on Windows, like a synchronous command.
        .on_new_window(move |u, _| {
            if win_app.state::<Svc>().navigate(&u) {
                open_link_window(&win_app, u);
            }
            NewWindowResponse::Deny
        })
        .on_document_title_changed(move |w, title| {
            if let Err(e) = w.set_title(&title) {
                eprintln!("doc-view-gui: set title: {e}");
            }
            if let Err(e) = title_app.state::<Svc>().retitle(&title_doc, &title) {
                eprintln!("doc-view-gui: save title: {e}");
            }
        })
        .build()
        .map_err(|e| e.to_string())
        .map(|window| mark_open_until_closed(app, window, doc))
}

/// Marks the doc open now, and closed when the user closes its window (not
/// when the app is quitting).
fn mark_open_until_closed(app: &AppHandle, window: tauri::WebviewWindow, doc: &DocRef) {
    let svc = app.state::<Svc>();
    if let Err(e) = svc.set_open(doc, true) {
        eprintln!("doc-view-gui: save open mark: {e}");
    }
    let (app, doc) = (app.clone(), doc.clone());
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed)
            && !app.state::<Quitting>().0.load(Ordering::SeqCst)
        {
            if let Err(e) = app.state::<Svc>().set_open(&doc, false) {
                eprintln!("doc-view-gui: save open mark: {e}");
            }
        }
    });
}

/// Opens an allowed doc link in its own doc window. Built on another thread:
/// creating a window from a webview callback would deadlock on Windows, like
/// a synchronous command. A link that is not a doc is logged and ignored.
fn open_link_window(app: &AppHandle, url: url::Url) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let opened = app.state::<Svc>().open(url.as_str(), now());
        match opened.map(|doc| open_doc_window(&app, &doc)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("doc-view-gui: open window: {e}"),
            Err(e) => eprintln!("doc-view-gui: link ignored: {e}"),
        }
    });
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    tauri::Builder::default()
        // First plugin, as the plugin requires: a second launch focuses the
        // running app's library window and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("library") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![
            library_list,
            open_link,
            open_doc,
            pin,
            remove
        ])
        .setup(|app| {
            let policy = load_policy(&app.path().app_config_dir()?.join("config.json"))?;
            let store = JsonStore::new(app.path().app_data_dir()?.join("library.json"));
            app.manage(Service::new(store, SystemOpener, policy)?);
            app.manage(Quitting::default());
            // Created after the state exists, so no command can run before it.
            let library =
                WebviewWindowBuilder::new(app, "library", WebviewUrl::App("index.html".into()))
                    .title("Claude Docs")
                    .inner_size(560.0, 640.0)
                    .min_inner_size(420.0, 360.0)
                    .build()?;
            // Closing the library window quits the app; open docs reopen next start.
            library.on_window_event({
                let app = app.handle().clone();
                move |event| {
                    if matches!(event, WindowEvent::Destroyed) {
                        app.state::<Quitting>().0.store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                }
            });
            for doc in app.state::<Svc>().to_restore() {
                if let Err(e) = open_doc_window(app.handle(), &doc) {
                    eprintln!("doc-view-gui: restore window: {e}");
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}
