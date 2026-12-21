// Toolbar logic. `withGlobalTauri` exposes the IPC API as `window.__TAURI__`.
const invoke = window.__TAURI__.core.invoke;

const preview = document.getElementById("preview");
const message = document.getElementById("message");
const hotkeyDot = document.getElementById("hotkey-dot");
const hotkeyLabel = document.getElementById("hotkey-label");
const hotkeyInput = document.getElementById("hotkey-input");
const grabButton = document.getElementById("grab");

let lastGrab = null;
let currentShortcut = "";
let warnedAboutHotkey = false;

function setMessage(text, isError = false) {
  message.textContent = text || "";
  message.classList.toggle("error", isError);
}

function showGrab(text) {
  lastGrab = text;
  preview.textContent = text;
  preview.classList.add("filled");
}

async function refreshStatus() {
  try {
    const status = await invoke("status");
    hotkeyDot.classList.toggle("on", status.shortcut_registered);
    hotkeyDot.title = status.shortcut_registered
      ? `Hotkey ${status.shortcut} is active`
      : `Hotkey ${status.shortcut} is not registered`;
    currentShortcut = status.shortcut;
    if (hotkeyInput.hidden) hotkeyLabel.textContent = status.shortcut;

    if (status.last_grab && !lastGrab) showGrab(status.last_grab);

    if (!status.shortcut_registered && !warnedAboutHotkey) {
      warnedAboutHotkey = true;
      setMessage(
        `Hotkey ${status.shortcut} is not bound — click it to change it, or use the buttons.`,
        true,
      );
    }
  } catch (error) {
    setMessage(`Status failed: ${error}`, true);
  }
}

async function run(label, command, args = {}) {
  grabButton.disabled = true;
  setMessage(`${label}…`);
  try {
    return await invoke(command, args);
  } catch (error) {
    setMessage(`${label} failed: ${error}`, true);
    return null;
  } finally {
    grabButton.disabled = false;
  }
}

function startHotkeyEdit() {
  hotkeyInput.value = currentShortcut;
  hotkeyLabel.hidden = true;
  hotkeyInput.hidden = false;
  hotkeyInput.focus();
  hotkeyInput.select();
}

function stopHotkeyEdit() {
  hotkeyInput.hidden = true;
  hotkeyLabel.hidden = false;
}

async function commitHotkeyEdit() {
  const value = hotkeyInput.value.trim();
  stopHotkeyEdit();
  if (!value || value === currentShortcut) return;
  const result = await run("Saving", "set_shortcut", { shortcut: value });
  if (result !== null) {
    currentShortcut = value;
    hotkeyLabel.textContent = value;
    setMessage(result);
  }
}

hotkeyLabel.addEventListener("click", startHotkeyEdit);
hotkeyInput.addEventListener("keydown", (event) => {
  if (event.key === "Enter") {
    event.preventDefault();
    commitHotkeyEdit();
  } else if (event.key === "Escape") {
    stopHotkeyEdit();
  }
});
hotkeyInput.addEventListener("blur", () => {
  if (!hotkeyInput.hidden) stopHotkeyEdit();
});

document.getElementById("grab").addEventListener("click", async () => {
  const text = await run("Grabbing", "grab_selection");
  if (text) {
    showGrab(text);
    setMessage(`Grabbed ${text.length} characters — now paste in Grammarly (Ctrl+V).`);
  }
});

document.getElementById("open").addEventListener("click", async () => {
  const result = await run("Opening", "show_editor");
  if (result !== null) setMessage("Editor shown.");
});

document.getElementById("copy").addEventListener("click", async () => {
  if (!lastGrab) {
    setMessage("Nothing grabbed yet.", true);
    return;
  }
  const result = await run("Copying", "copy_to_clipboard", { text: lastGrab });
  if (result !== null) setMessage("Copied the last grab to the clipboard.");
});

document.getElementById("reload").addEventListener("click", async () => {
  const result = await run("Reloading", "reload_editor");
  if (result !== null) setMessage("Editor reloaded.");
});

document.getElementById("browser").addEventListener("click", async () => {
  const result = await run("Launching", "open_editor_in_browser");
  if (result !== null) setMessage("Opened in your default browser.");
});

function quitApp() {
  invoke("quit").catch(() => {});
}

document.getElementById("quit").addEventListener("click", quitApp);
window.addEventListener("keydown", (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "q") {
    event.preventDefault();
    quitApp();
  }
});

refreshStatus();
setInterval(refreshStatus, 2000);
