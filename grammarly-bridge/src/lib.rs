mod commands;
mod config;
mod logging;
mod platform;
mod shortcut;

use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use config::Config;
use tauri::{Manager, WindowEvent};
use webkit2gtk::WebViewExt;

/// Prevent a second copy from launching and fighting over the same WebKit data
/// directory (which makes the webview fail with "Operation was cancelled").
fn acquire_instance_lock() -> Result<Option<File>, std::io::Error> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join("grammarly-bridge.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(_) => Ok(None),
    }
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Recover from transient WebKit load failures instead of leaving the raw
/// "Operation was cancelled" error page on screen.
fn attach_editor_guard(editor: &tauri::WebviewWindow, initial_url: &str) {
    let initial_url = initial_url.to_string();
    let retries = Arc::new(AtomicU32::new(0));
    let result = editor.with_webview(move |webview| {
        let view = webview.inner();

        let reset = retries.clone();
        view.connect_load_changed(move |view, event| {
            let uri = view.uri().unwrap_or_default();
            match event {
                webkit2gtk::LoadEvent::Started => {
                    logging::info(format!("editor load started: {uri}"));
                }
                webkit2gtk::LoadEvent::Redirected => {
                    logging::info(format!("editor redirected: {uri}"));
                }
                webkit2gtk::LoadEvent::Committed => {
                    reset.store(0, Ordering::SeqCst);
                    logging::info(format!("editor committed: {uri}"));
                }
                webkit2gtk::LoadEvent::Finished => {
                    reset.store(0, Ordering::SeqCst);
                    logging::info(format!("editor load finished: {uri}"));
                }
                _ => {}
            }
        });

        view.connect_load_failed(move |view, _event, uri, error| {
            // Grammarly's sign-in page redirects between /signin and /signup;
            // WebKit reports the superseded request as "Load request
            // cancelled". That is normal navigation, not a failure — ignore it
            // (suppressing WebKit's error page) and never retry, or we would
            // fight the site's redirect in an endless loop.
            if error.matches(webkit2gtk::NetworkError::Cancelled) {
                return true;
            }

            logging::error(format!("editor failed to load {uri}: {error}"));
            let retry_url = if uri.starts_with("http") {
                uri.to_string()
            } else {
                initial_url.clone()
            };
            if retries.fetch_add(1, Ordering::SeqCst) == 0 {
                let view = view.clone();
                let url = retry_url.clone();
                webkit2gtk::glib::timeout_add_seconds_local_once(1, move || {
                    view.load_uri(&url);
                });
                return true;
            }

            let url = html_escape(&retry_url);
            let message = html_escape(&error.to_string());
            let html = format!(
                "<!doctype html><html><head><meta charset=\"utf-8\">\
                 <title>Grammarly Bridge</title><style>\
                 :root{{color-scheme:light dark}}body{{font:14px/1.5 system-ui,sans-serif;\
                 padding:32px;max-width:620px}}code{{word-break:break-word}}\
                 a{{display:inline-block;margin-top:16px;padding:8px 14px;border-radius:6px;\
                 background:#15c39a;color:#06231c;text-decoration:none;font-weight:600}}\
                 </style></head><body><h2>Could not load Grammarly</h2>\
                 <p>The embedded browser reported:</p><p><code>{message}</code></p>\
                 <a href=\"{url}\">Try again</a></body></html>"
            );
            view.load_html(&html, Some(&retry_url));
            true
        });
    });
    if let Err(error) = result {
        logging::error(format!("could not attach editor load guard: {error}"));
    }
}

pub fn run() {
    logging::init();

    // Hold this lock for the lifetime of the process.
    let _instance_lock = match acquire_instance_lock() {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            logging::error("already running — use the existing window or quit it first.");
            return;
        }
        Err(error) => {
            logging::error(format!("could not create the instance lock: {error}"));
            None
        }
    };

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::grab_selection,
            commands::read_primary,
            commands::read_clipboard,
            commands::copy_to_clipboard,
            commands::show_editor,
            commands::hide_editor,
            commands::reload_editor,
            commands::open_editor_in_browser,
            commands::set_shortcut,
            commands::status,
            commands::quit,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                match window.label() {
                    // Closing the editor with the window X just hides it so
                    // the app (and the signed-in session) stays alive.
                    "editor" => {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    // Closing the toolbar quits the whole app.
                    "toolbar" => window.app_handle().exit(0),
                    _ => {}
                }
            }
        })
        .setup(|app| {
            let config = Config::load();

            // Keep the editor window in sync with the configurable URL.
            if let Some(editor) = app.get_webview_window("editor") {
                let current = editor.url().ok();
                let same = current
                    .as_ref()
                    .map(|url| {
                        url.as_str().trim_end_matches('/')
                            == config.grammarly_url.trim_end_matches('/')
                    })
                    .unwrap_or(false);
                if !same {
                    match tauri::Url::parse(&config.grammarly_url) {
                        Ok(url) => {
                            if let Err(error) = editor.navigate(url) {
                                logging::error(format!(
                                    "could not open {}: {error}",
                                    config.grammarly_url
                                ));
                            }
                        }
                        Err(error) => logging::error(format!(
                            "invalid grammarly_url `{}`: {error}",
                            config.grammarly_url
                        )),
                    }
                }
                attach_editor_guard(&editor, &config.grammarly_url);
            }

            // The hotkey is a convenience, not a requirement: if the portal
            // cannot bind it the toolbar still works with its own buttons.
            let handle = app.handle().clone();
            let app_id = app.config().identifier.clone();
            tauri::async_runtime::spawn(async move {
                let result = shortcut::run(&app_id, move |_event| {
                    let handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        match commands::grab_and_show(&handle).await {
                            Ok(text) => {
                                logging::info(format!(
                                    "grabbed {} characters",
                                    text.chars().count()
                                ));
                            }
                            Err(error) => {
                                logging::error(format!("grab failed: {error}"));
                            }
                        }
                    });
                })
                .await;

                match result {
                    Ok(()) => commands::mark_shortcut_registered(),
                    Err(error) => logging::error(format!("hotkey unavailable: {error:#}")),
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running grammarly-bridge");
}
