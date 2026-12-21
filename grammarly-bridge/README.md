# Grammarly Bridge

A small Linux desktop companion that gives you a Grammarly-style always-available
editor window: select text anywhere → hit a hotkey → paste it into Grammarly's
web editor in its own window.

It wraps Grammarly's **public web editor** (`app.grammarly.com`) in a native
window. It does **not** reverse-engineer Grammarly's apps, APIs, or private
endpoints, it is for **personal use only**, and it is not affiliated with or
endorsed by Grammarly. Please do not distribute it branded as "Grammarly".

This is a separate app from WriteIt; it lives in its own subdirectory and is
deliberately not wired into the WriteIt build.

## How it works

Two Tauri windows:

| Window     | Contents                                | Purpose |
| ---------- | --------------------------------------- | ------- |
| `toolbar`  | local HTML (`ui/`)                      | small always-on-top control strip with buttons and a preview of the grabbed text |
| `editor`   | `https://app.grammarly.com`             | the Grammarly editor, hidden until you ask for it |

- The **editor window has no Tauri capabilities**, so the external page cannot
  invoke any app commands. Only the local `toolbar` window can.
- The **hotkey** is registered automatically at startup through the XDG
  GlobalShortcuts portal (the Wayland-native way) — there is no separate
  "add shortcut" step in system settings. Because the portal only identifies
  non-sandboxed apps that have a matching `.desktop` file, the app writes one
  to `~/.local/share/applications/<app-id>.desktop` on launch and registers
  its app ID. If binding still fails, the app runs without the hotkey and you
  can use the toolbar buttons instead.
- **Clipboard/selection access** prefers `wl-clipboard-rs` (pure Wayland, no
  external tools) and falls back to `xclip`/`xsel` on X11/XWayland.

## Build and run

```sh
cd grammarly-bridge
cargo run          # add CARGO_TARGET_DIR=../target to reuse WriteIt's build cache
```

Requirements: Rust, WebKitGTK 2.52+, GTK3, `xdg-desktop-portal` with a
GlobalShortcuts backend (`xdg-desktop-portal-gnome` on GNOME).

## Usage

1. **Sign in once.** Click **Open Grammarly**; the window opens Grammarly's
   sign-in page (`https://www.grammarly.com/signin`). Use your email/password
   (or the sign-in provider Grammarly offers). Cookies are persisted in
   `~/.local/share/com.kingston.grammarlybridge`, so the session survives
   restarts.
2. Select text in any application.
3. Press the hotkey (default `<Ctrl><Shift>g`) or click **Grab selection**.
4. The text lands in the clipboard and the Grammarly window opens — paste
   (`Ctrl+V`) into the editor.
5. Fix it in Grammarly, copy the result, paste it back.

Window controls:

- The toolbar has a native title bar and can be dragged; the header is also a
  drag handle.
- **Quit** (the `✕` in the toolbar header, or `Ctrl+Q`) quits the app.
- Closing the editor window with its X hides it; the session stays alive so the
  hotkey can reopen it. Closing the toolbar also quits the app.

Only one instance runs at a time; launching a second copy prints a message and
exits so the two copies do not corrupt the WebKit profile.

The hotkey shown in the toolbar can be clicked to edit; changes are saved to
the config file and take effect on restart.

## Configuration

`~/.config/grammarly-bridge/config.json`:

```json
{
  "grammarly_url": "https://www.grammarly.com/signin",
  "shortcut": "<Ctrl><Shift>g",
  "shortcut_id": "grammarly-bridge-grab"
}
```

`grammarly_url` is also used for the **In browser** button and is loaded into
the editor window at startup if it differs from the built-in URL.

The shortcut string uses the XDG "shortcuts" trigger syntax
(`<Ctrl><Shift>g`, `<Alt>space`, …).

## Wayland notes (GNOME)

- **Selection grabbing depends on compositor support.** The robust way to read
  someone else's selection is the `ext-data-control`/`wlr-data-control`
  protocol (what `wl-clipboard-rs` uses). Mutter does not implement it, so on
  GNOME the Wayland path fails with a missing-protocol error and the app falls
  back to `xclip`/`xsel` through XWayland (`DISPLAY`). Install `xclip` to use
  that fallback. If neither path is available, the app reports the error with
  a hint; select the text, copy it with Ctrl+C, and paste it into the editor.
- **Diagnostics.** `cargo run --example probe` checks for the data-control
  protocols, `cargo run --example selection_probe listen|set` prints
  primary/clipboard offers, and `cargo run --example focus_probe` opens a
  small window and logs offers delivered on keyboard focus.
- **Always-on-top and focus are hints, not guarantees.** Wayland compositors
  decide where windows go; GNOME may refuse to raise or focus the editor
  window automatically.
- **The global shortcut needs a portal backend.** On GNOME that is
  `xdg-desktop-portal-gnome`; if binding fails, the terminal output explains
  which trigger was rejected.

## Logs and diagnostics

The app writes startup, navigation, clipboard, hotkey and panic/backtrace
messages to:

```
~/.local/state/grammarly-bridge/app.log
```

To collect a bug-report bundle (logs, session/env, package versions, portal
configuration, config, `.desktop` entry, WebKit profile metadata with cookie
values redacted, crash/journal entries, and a Wayland protocol probe):

```sh
scripts/collect-diagnostics.sh
```

It writes a timestamped directory and `.tar.gz` under
`~/grammarly-bridge-diagnostics/` (or pass a custom output directory).

## Scope / non-goals

- No reverse engineering of Grammarly clients or private APIs.
- No automatic "send the corrected text back to your editor" yet — that needs
  accessibility (AT-SPI) or input synthesis and is deferred.
- Not for redistribution under Grammarly's name or marks.
