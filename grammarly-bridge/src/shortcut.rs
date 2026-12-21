//! Global hotkey registration through the XDG GlobalShortcuts portal.
//!
//! This is the Wayland-native way to get a system-wide hotkey: the compositor
//! (or its portal backend) owns the binding, so it works without X11 grab
//! tricks. Binding is best-effort — when the portal is missing the app still
//! runs, just without the hotkey.

use std::fs;
use std::path::PathBuf;

use anyhow::{anyhow, bail, Context, Result};
use ashpd::desktop::global_shortcuts::{
    Activated, BindShortcutsOptions, GlobalShortcuts, NewShortcut,
};
use ashpd::desktop::{CreateSessionOptions, Session};
use ashpd::{register_host_app, AppID};
use futures_util::StreamExt;

use crate::config::Config;

/// The portal host registry only accepts an app ID that matches the basename
/// of an installed `.desktop` file. When running from `cargo run` nothing has
/// installed one yet, so write it to `~/.local/share/applications` if needed.
fn ensure_desktop_entry(app_id: &str) -> Result<PathBuf> {
    let data_dir = dirs::data_dir()
        .ok_or_else(|| anyhow!("could not determine the user data directory"))?;
    let applications = data_dir.join("applications");
    fs::create_dir_all(&applications)
        .with_context(|| format!("could not create {}", applications.display()))?;
    let path = applications.join(format!("{app_id}.desktop"));

    let exe = std::env::current_exe().context("could not determine the executable path")?;
    let exe = exe.to_string_lossy();
    let exec = if exe.contains([' ', '\t', '"', '\'']) {
        format!("\"{}\"", exe.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        exe.into_owned()
    };
    let icon = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("icons")
        .join("icon.png");
    let contents = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Grammarly Bridge\n\
         Comment=Grab a selection and open the Grammarly web editor\n\
         Exec={exec}\n\
         Icon={}\n\
         Terminal=false\n\
         Categories=Utility;\n",
        icon.display()
    );

    if fs::read_to_string(&path).ok().as_deref() != Some(contents.as_str()) {
        fs::write(&path, contents)
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(path)
}

/// Register the configured shortcut and invoke `on_activate` for every press.
///
/// Resolves only when the portal disappears; callers should treat an error as
/// "hotkey unavailable" rather than fatal.
pub async fn run<F>(app_id: &str, on_activate: F) -> Result<()>
where
    F: Fn(Activated) + Send + Sync + 'static,
{
    let config = Config::load();

    // Non-sandboxed (host) apps are not identified by the portal unless they
    // register their application ID first. Without this, creating a session
    // fails with `org.freedesktop.portal.Error.NotAllowed: An app id is required`.
    let app_id = AppID::try_from(app_id)
        .map_err(|error| anyhow!("invalid application id from tauri.conf.json: {error}"))?;
    ensure_desktop_entry(&app_id)?;
    register_host_app(app_id.clone())
        .await
        .map_err(|error| {
            anyhow!(
                "could not register the app `{app_id}` with the portal (desktop file: {}): {error}",
                ensure_desktop_entry(&app_id)
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|error| error.to_string())
            )
        })?;

    let portal = GlobalShortcuts::new()
        .await
        .map_err(|error| anyhow!("GlobalShortcuts portal unavailable: {error}"))?;

    let session: Session<GlobalShortcuts> = portal
        .create_session(CreateSessionOptions::default())
        .await
        .map_err(|error| anyhow!("could not create a shortcut session: {error}"))?;

    let shortcut = NewShortcut::new(
        config.shortcut_id.clone(),
        "Grab the selection and open the Grammarly window",
    )
    .preferred_trigger(Some(config.shortcut.as_str()));

    let request = portal
        .bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default())
        .await
        .map_err(|error| {
            anyhow!(
                "could not bind `{}` (edit `shortcut` in {}): {error}",
                config.shortcut,
                config_path_hint(),
            )
        })?;

    // The portal reports which shortcuts actually took effect; it may silently
    // drop a trigger that conflicts with an existing binding.
    let bound = request
        .response()
        .map_err(|error| anyhow!("the portal rejected the shortcut: {error}"))?;
    let bound = bound.shortcuts();
    if bound.is_empty() {
        bail!("the portal accepted no shortcuts for `{}`", config.shortcut);
    }
    let bound_ids: Vec<&str> = bound.iter().map(|item| item.id()).collect();
    crate::logging::info(format!(
        "global shortcut active: {} ({})",
        config.shortcut,
        bound_ids.join(", ")
    ));

    let mut activated = portal
        .receive_activated()
        .await
        .map_err(|error| anyhow!("could not listen for shortcut presses: {error}"))?;

    while let Some(event) = activated.next().await {
        on_activate(event);
    }

    bail!("the GlobalShortcuts portal stopped sending events")
}

fn config_path_hint() -> String {
    Config::path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "the config file".to_string())
}
