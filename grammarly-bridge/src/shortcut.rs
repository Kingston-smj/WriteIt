//! Global hotkey registration through the XDG GlobalShortcuts portal.
//!
//! This is the Wayland-native way to get a system-wide hotkey: the compositor
//! (or its portal backend) owns the binding, so it works without X11 grab
//! tricks. Binding is best-effort — when the portal is missing the app still
//! runs, just without the hotkey.

use anyhow::{anyhow, bail, Result};
use ashpd::desktop::global_shortcuts::{
    Activated, BindShortcutsOptions, GlobalShortcuts, NewShortcut,
};
use ashpd::desktop::{CreateSessionOptions, Session};
use futures_util::StreamExt;

use crate::config::Config;

/// Register the configured shortcut and invoke `on_activate` for every press.
///
/// Resolves only when the portal disappears; callers should treat an error as
/// "hotkey unavailable" rather than fatal.
pub async fn run<F>(on_activate: F) -> Result<()>
where
    F: Fn(Activated) + Send + Sync + 'static,
{
    let config = Config::load();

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
    println!(
        "[grammarly-bridge] global shortcut active: {} ({})",
        config.shortcut,
        bound_ids.join(", ")
    );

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
