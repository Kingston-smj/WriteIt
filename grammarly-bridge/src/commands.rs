//! Commands exposed to the local toolbar UI.
//!
//! Everything that touches the system clipboard runs on a blocking worker so a
//! slow or unresponsive selection owner cannot freeze the window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::config::Config;
use crate::platform;

/// Text captured by the most recent grab, shown as a preview in the toolbar.
static LAST_GRAB: Mutex<Option<String>> = Mutex::new(None);

/// Set once the global shortcut is confirmed by the portal.
static SHORTCUT_REGISTERED: AtomicBool = AtomicBool::new(false);

pub fn mark_shortcut_registered() {
    SHORTCUT_REGISTERED.store(true, Ordering::Relaxed);
}

/// Run a possibly-blocking platform call off the async runtime.
async fn blocking<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, anyhow::Error> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| format!("clipboard worker failed: {error}"))?
        .map_err(|error| format!("{error:#}"))
}

fn editor_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    app.get_webview_window("editor")
        .ok_or_else(|| "the editor window is missing".to_string())
}

async fn grab_primary() -> Result<String, String> {
    let text = blocking(platform::read_primary).await?;
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("the primary selection is empty — highlight some text first".to_string());
    }
    Ok(text)
}

fn remember(text: &str) {
    if let Ok(mut slot) = LAST_GRAB.lock() {
        *slot = Some(text.to_string());
    }
}

/// The hotkey path: capture the selection, then reveal the editor window.
pub async fn grab_and_show(app: &AppHandle) -> Result<String, String> {
    let text = grab_primary().await?;
    remember(&text);
    reveal_editor(app)?;
    Ok(text)
}

fn reveal_editor(app: &AppHandle) -> Result<(), String> {
    let window = editor_window(app)?;
    window.unminimize().map_err(|error| error.to_string())?;
    window.show().map_err(|error| error.to_string())?;
    // Focus is best-effort: some Wayland compositors refuse to steal focus.
    let _ = window.set_focus();
    Ok(())
}

#[derive(Serialize)]
pub struct Status {
    /// `wayland`, `x11` or `unknown`.
    pub session: String,
    pub shortcut: String,
    pub shortcut_registered: bool,
    pub config_path: String,
    pub editor_url: String,
    pub last_grab: Option<String>,
}

#[tauri::command]
pub async fn grab_selection() -> Result<String, String> {
    let text = grab_primary().await?;
    remember(&text);
    // Make the captured text pasteable everywhere, not just in the editor.
    if let Err(error) = blocking({
        let text = text.clone();
        move || platform::write_clipboard(&text)
    })
    .await
    {
        crate::logging::error(format!("could not update the clipboard: {error}"));
    }
    Ok(text)
}

#[tauri::command]
pub async fn read_primary() -> Result<String, String> {
    blocking(platform::read_primary).await
}

#[tauri::command]
pub async fn read_clipboard() -> Result<String, String> {
    blocking(platform::read_clipboard).await
}

#[tauri::command]
pub async fn copy_to_clipboard(text: String) -> Result<(), String> {
    blocking(move || platform::write_clipboard(&text)).await
}

#[tauri::command]
pub fn show_editor(app: AppHandle) -> Result<(), String> {
    reveal_editor(&app)
}

#[tauri::command]
pub fn hide_editor(app: AppHandle) -> Result<(), String> {
    editor_window(&app)?
        .hide()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn reload_editor(app: AppHandle) -> Result<(), String> {
    editor_window(&app)?
        .eval("window.location.reload()")
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn open_editor_in_browser() -> Result<(), String> {
    let url = Config::load().grammarly_url;
    open::that(&url).map_err(|error| format!("could not open {url}: {error}"))
}

/// Persist a new hotkey. Registration happens at startup, so the change takes
/// effect on the next launch — the portal does not support rebinding live.
#[tauri::command]
pub fn set_shortcut(shortcut: String) -> Result<String, String> {
    let shortcut = shortcut.trim().to_string();
    if shortcut.is_empty() || shortcut.len() > 64 {
        return Err("the shortcut must be between 1 and 64 characters".to_string());
    }
    let mut config = Config::load();
    config.shortcut = shortcut.clone();
    config.save().map_err(|error| format!("{error:#}"))?;
    Ok(format!("Saved `{shortcut}` — restart the app to bind it."))
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn status() -> Status {
    let config = Config::load();
    Status {
        session: platform::session_kind().to_string(),
        shortcut: config.shortcut,
        shortcut_registered: SHORTCUT_REGISTERED.load(Ordering::Relaxed),
        config_path: Config::path()
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        editor_url: config.grammarly_url,
        last_grab: LAST_GRAB.lock().ok().and_then(|slot| slot.clone()),
    }
}
