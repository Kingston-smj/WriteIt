//! Clipboard access for Wayland and X11.
//!
//! On Wayland there is no global "selection" to read: an app owns the selection
//! and serves it on request, so reading must go through the Wayland protocol.
//! `wl-clipboard-rs` speaks that protocol directly, which keeps this app free of
//! external `wl-copy`/`wl-paste`/`xclip` dependencies. X11 keeps the old `xclip`
//! fallback for sessions where the Wayland path is unavailable.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};

const READ_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// Middle-click selection: what the user highlights with the mouse.
    Primary,
    /// Ctrl+C clipboard.
    Clipboard,
}

impl Selection {
    fn label(self) -> &'static str {
        match self {
            Selection::Primary => "primary selection",
            Selection::Clipboard => "clipboard",
        }
    }
}

/// True when we should prefer the native Wayland clipboard path.
pub fn is_wayland() -> bool {
    if !std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty()) {
        return false;
    }
    if let Ok(session) = std::env::var("XDG_SESSION_TYPE") {
        let session = session.trim().to_ascii_lowercase();
        if session == "x11" || session == "tty" {
            return false;
        }
    }
    true
}

pub fn session_kind() -> &'static str {
    if is_wayland() {
        "wayland"
    } else if std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty()) {
        "x11"
    } else {
        "unknown"
    }
}

pub fn read_primary() -> Result<String> {
    read_selection(Selection::Primary)
}

pub fn read_clipboard() -> Result<String> {
    read_selection(Selection::Clipboard)
}

/// Replace the clipboard contents.
pub fn write_clipboard(text: &str) -> Result<()> {
    write_selection(Selection::Clipboard, text)
}

/// Replace the primary selection (used when sending a grab back to an app).
#[allow(dead_code)]
pub fn write_primary(text: &str) -> Result<()> {
    write_selection(Selection::Primary, text)
}

fn has_display() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

/// Add a practical hint when the compositor does not implement the data-control
/// protocol that `wl-clipboard-rs` needs to access another app's selection.
fn with_wayland_hint(message: String) -> String {
    let lower = message.to_ascii_lowercase();
    let missing_protocol = lower.contains("data-control")
        || lower.contains("data_control")
        || lower.contains("missingprotocol")
        || lower.contains("not supported by the compositor");
    if missing_protocol {
        format!(
            "{message}\n\nHint: this compositor (GNOME/Mutter does not implement \
             ext-data-control or wlr-data-control) does not let a background app read \
             another app's selection over Wayland. Install `xclip` (for example \
             `sudo apt install xclip`) so the XWayland clipboard fallback can be used, \
             or select the text, press Ctrl+C, and paste it into the editor manually."
        )
    } else {
        message
    }
}

fn read_selection(selection: Selection) -> Result<String> {
    let mut wayland_error = None;
    if is_wayland() {
        match read_wayland(selection) {
            Ok(text) => return Ok(text),
            Err(error) => {
                if has_display() {
                    crate::logging::error(format!(
                        "Wayland read failed, trying X11: {error:#}"
                    ));
                }
                wayland_error = Some(error);
            }
        }
    }

    match read_x11(selection) {
        Ok(text) => Ok(text),
        Err(x11_error) => {
            let message = match wayland_error {
                Some(wayland_error) if has_display() => format!(
                    "could not read the {}: Wayland failed: {wayland_error:#}; X11 fallback failed: {x11_error:#}",
                    selection.label()
                ),
                Some(wayland_error) => format!(
                    "could not read the {} over Wayland: {wayland_error:#}",
                    selection.label()
                ),
                None => return Err(x11_error)
                    .with_context(|| format!("could not read the {}", selection.label())),
            };
            bail!("{}", with_wayland_hint(message));
        }
    }
}

fn write_selection(selection: Selection, text: &str) -> Result<()> {
    let mut wayland_error = None;
    if is_wayland() {
        match write_wayland(selection, text) {
            Ok(()) => return Ok(()),
            Err(error) => {
                if has_display() {
                    crate::logging::error(format!(
                        "Wayland write failed, trying X11: {error:#}"
                    ));
                }
                wayland_error = Some(error);
            }
        }
    }

    match write_x11(selection, text) {
        Ok(()) => Ok(()),
        Err(x11_error) => {
            let message = match wayland_error {
                Some(wayland_error) if has_display() => format!(
                    "could not write the {}: Wayland failed: {wayland_error:#}; X11 fallback failed: {x11_error:#}",
                    selection.label()
                ),
                Some(wayland_error) => format!(
                    "could not write the {} over Wayland: {wayland_error:#}",
                    selection.label()
                ),
                None => return Err(x11_error)
                    .with_context(|| format!("could not write the {}", selection.label())),
            };
            bail!("{}", with_wayland_hint(message));
        }
    }
}

// --- Wayland ----------------------------------------------------------------

fn read_wayland(selection: Selection) -> Result<String> {
    let clipboard_type = match selection {
        Selection::Primary => wl_clipboard_rs::paste::ClipboardType::Primary,
        Selection::Clipboard => wl_clipboard_rs::paste::ClipboardType::Regular,
    };

    // The read blocks until the selection owner responds, so run it on its own
    // thread with a deadline: an unresponsive owner must not stall the app.
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let result = (|| -> Result<String> {
            let (mut pipe, mime_type) = wl_clipboard_rs::paste::get_contents(
                clipboard_type,
                wl_clipboard_rs::paste::Seat::Unspecified,
                wl_clipboard_rs::paste::MimeType::Text,
            )
            .map_err(|error| anyhow!("{error}"))?;

            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut pipe, &mut bytes)
                .with_context(|| format!("could not read the {mime_type} payload"))?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        })();
        let _ = sender.send(result);
    });

    match receiver.recv_timeout(READ_TIMEOUT) {
        Ok(result) => result,
        Err(_) => bail!(
            "timed out reading the {} (the app that owns it did not respond)",
            selection.label()
        ),
    }
}

fn write_wayland(selection: Selection, text: &str) -> Result<()> {
    let clipboard_type = match selection {
        Selection::Primary => wl_clipboard_rs::copy::ClipboardType::Primary,
        Selection::Clipboard => wl_clipboard_rs::copy::ClipboardType::Regular,
    };

    let mut options = wl_clipboard_rs::copy::Options::new();
    options.clipboard(clipboard_type);
    // By default `copy()` hands serving to a background thread and returns once
    // the selection is ours, which is exactly what we want here.
    options.copy(
        wl_clipboard_rs::copy::Source::Bytes(text.as_bytes().into()),
        wl_clipboard_rs::copy::MimeType::Text,
    )
    .map_err(|error| anyhow!("{error}"))?;
    Ok(())
}

// --- X11 fallback ------------------------------------------------------------

fn read_x11(selection: Selection) -> Result<String> {
    let flag = match selection {
        Selection::Primary => "-selection",
        Selection::Clipboard => "-selection",
    };
    let name = match selection {
        Selection::Primary => "primary",
        Selection::Clipboard => "clipboard",
    };

    for program in ["xclip", "xsel"] {
        let mut command = Command::new(program);
        command.arg(flag).arg(name);
        if program == "xclip" {
            command.arg("-out");
        } else {
            command.arg("--output");
        }
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        match command.output() {
            Ok(output) if output.status.success() => {
                return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
            }
            // Tool exists but failed; try the next one.
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("no clipboard tool available (install `xclip` for X11 sessions)");
}

fn write_x11(selection: Selection, text: &str) -> Result<()> {
    let name = match selection {
        Selection::Primary => "primary",
        Selection::Clipboard => "clipboard",
    };

    for program in ["xclip", "xsel"] {
        let mut command = Command::new(program);
        command.arg("-selection").arg(name);
        if program == "xclip" {
            command.arg("-in");
        } else {
            command.arg("--input");
        }
        command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
            // Dropping stdin signals EOF: the tool has everything it needs and
            // keeps serving the selection on its own. We deliberately do not
            // wait on it, so the selection outlives this call.
        }
        std::mem::forget(child);
        return Ok(());
    }
    bail!("no clipboard tool available (install `xclip` for X11 sessions)");
}
