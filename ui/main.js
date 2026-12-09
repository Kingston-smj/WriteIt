const STORAGE_URL = "writeit.baseUrl";
const STORAGE_MODEL = "writeit.model";
const ACTION = {
  grammar: "Correct",
  tone: "Analyze tone",
  rewrite: "Rewrite",
};

const draft = document.querySelector("#draft");
const result = document.querySelector("#result");
const count = document.querySelector("#count");
const status = document.querySelector("#status");
const modelSelect = document.querySelector("#model");
const baseUrl = document.querySelector("#base-url");
const runButton = document.querySelector("#run");
const toneChip = document.querySelector("#tone-chip");
const copyButton = document.querySelector("#copy");
const replaceButton = document.querySelector("#replace");
const modeButtons = [...document.querySelectorAll(".mode")];

let mode = "grammar";
let suggestion = "";
let tauri = null;
let busy = false;

baseUrl.value = localStorage.getItem(STORAGE_URL) || "http://127.0.0.1:11434";

function setStatus(message, kind) {
  status.textContent = message;
  status.className = `status${kind ? ` ${kind}` : ""}`;
}

function showModelPlaceholder(label) {
  modelSelect.replaceChildren();
  const option = document.createElement("option");
  option.value = "";
  option.textContent = label;
  option.disabled = true;
  option.selected = true;
  modelSelect.append(option);
}

function wordCount(text) {
  const words = text.trim().match(/\S+/g);
  const countWords = words ? words.length : 0;
  return `${countWords} ${countWords === 1 ? "word" : "words"}`;
}

function selectedModel() {
  return modelSelect.value;
}

function remember() {
  localStorage.setItem(STORAGE_URL, baseUrl.value.trim());
  if (modelSelect.value) {
    localStorage.setItem(STORAGE_MODEL, modelSelect.value);
  }
}

function renderEmpty(message) {
  suggestion = "";
  toneChip.hidden = true;
  copyButton.disabled = true;
  replaceButton.disabled = true;
  result.className = "result empty";
  result.replaceChildren();
  const paragraph = document.createElement("p");
  paragraph.textContent = message;
  result.append(paragraph);
}

function renderError(message) {
  suggestion = "";
  toneChip.hidden = true;
  copyButton.disabled = true;
  replaceButton.disabled = true;
  result.className = "result";
  result.replaceChildren();
  const paragraph = document.createElement("p");
  paragraph.className = "error";
  paragraph.textContent = message;
  result.append(paragraph);
}

function renderSuggestion(payload) {
  suggestion = payload.corrected || "";
  toneChip.hidden = !payload.tone;
  toneChip.textContent = payload.tone || "";
  copyButton.disabled = !suggestion;
  replaceButton.disabled = !suggestion;
  result.className = "result";
  result.replaceChildren();

  const corrected = document.createElement("div");
  corrected.className = "corrected";
  corrected.textContent = payload.corrected || payload.original;
  result.append(corrected);

  if (payload.explanation) {
    const explanation = document.createElement("p");
    explanation.className = "explanation";
    explanation.textContent = payload.explanation;
    result.append(explanation);
  }
}

async function loadTauri() {
  if (!("__TAURI_INTERNALS__" in window)) {
    return null;
  }
  const [{ invoke }, clipboard] = await Promise.all([
    import("@tauri-apps/api/core"),
    import("@tauri-apps/plugin-clipboard-manager"),
  ]);
  return { invoke, clipboard };
}

async function refreshModels() {
  remember();
  if (!tauri) {
    setStatus("Open this screen in the WriteIt app to reach Ollama.", "bad");
    showModelPlaceholder("Available in the app");
    return;
  }

  setStatus("Checking Ollama…");
  try {
    const models = await tauri.invoke("list_models", { baseUrl: baseUrl.value.trim() });
    modelSelect.replaceChildren();
    if (!models.length) {
      showModelPlaceholder("No model installed");
      setStatus("Ollama is up, but no model is installed. Run ollama pull llama3.2.", "bad");
      return;
    }
    const saved = localStorage.getItem(STORAGE_MODEL);
    for (const name of models) {
      const option = document.createElement("option");
      option.value = name;
      option.textContent = name;
      if (name === saved) option.selected = true;
      modelSelect.append(option);
    }
    if (saved && !models.includes(saved) && modelSelect.options.length) {
      modelSelect.selectedIndex = 0;
    }
    remember();
    setStatus(`Connected · ${models.length} ${models.length === 1 ? "model" : "models"}`, "ok");
  } catch (error) {
    showModelPlaceholder("Ollama offline");
    setStatus("Ollama is not reachable.", "bad");
    renderError(String(error));
  }
}

async function runAnalysis() {
  if (busy) return;
  const text = draft.value;
  if (!text.trim()) {
    renderError("Enter some text first.");
    return;
  }
  if (!tauri) {
    renderError("Start the desktop app with npm run tauri dev.");
    return;
  }
  if (!selectedModel()) {
    renderError("Choose a model. If the list is empty, pull one with ollama pull llama3.2.");
    return;
  }

  busy = true;
  runButton.disabled = true;
  runButton.textContent = "Working…";
  try {
    const payload = await tauri.invoke("analyze", {
      text,
      mode,
      model: selectedModel(),
      baseUrl: baseUrl.value.trim(),
    });
    renderSuggestion(payload);
  } catch (error) {
    renderError(String(error));
  } finally {
    busy = false;
    runButton.disabled = false;
    runButton.textContent = ACTION[mode];
  }
}

async function pasteClipboard() {
  if (!tauri) {
    renderError("Clipboard paste is available in the desktop app.");
    return;
  }
  try {
    const text = await tauri.clipboard.readText();
    if (!text) {
      renderError("The clipboard is empty.");
      return;
    }
    draft.value = text;
    count.textContent = wordCount(draft.value);
    draft.focus();
  } catch (error) {
    renderError(String(error));
  }
}

async function copySuggestion() {
  if (!suggestion) return;
  if (tauri) {
    await tauri.clipboard.writeText(suggestion);
  } else if (navigator.clipboard) {
    await navigator.clipboard.writeText(suggestion);
  }
  setStatus("Copied the suggestion.", "ok");
}

modeButtons.forEach((button) => {
  button.addEventListener("click", () => {
    mode = button.dataset.mode;
    modeButtons.forEach((item) => {
      const active = item === button;
      item.classList.toggle("active", active);
      item.setAttribute("aria-selected", String(active));
    });
    runButton.textContent = ACTION[mode];
  });
});

draft.addEventListener("input", () => {
  count.textContent = wordCount(draft.value);
});

document.querySelector("#refresh").addEventListener("click", () => {
  refreshModels();
});
baseUrl.addEventListener("change", () => {
  refreshModels();
});
modelSelect.addEventListener("change", remember);
runButton.addEventListener("click", runAnalysis);
document.querySelector("#from-clipboard").addEventListener("click", pasteClipboard);
copyButton.addEventListener("click", copySuggestion);
replaceButton.addEventListener("click", () => {
  if (!suggestion) return;
  draft.value = suggestion;
  count.textContent = wordCount(draft.value);
  draft.focus();
});

document.addEventListener("keydown", (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
    event.preventDefault();
    runAnalysis();
  }
});

count.textContent = wordCount("");
renderEmpty("Corrections, tone notes, and rewrites show up here.");

loadTauri().then((api) => {
  tauri = api;
  refreshModels();
});
