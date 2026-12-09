# WriteIt

WriteIt is a local writing assistant for Linux. It corrects grammar, describes tone, and rewrites a passage with a model running in [Ollama](https://ollama.com). Text is sent to `127.0.0.1` only.

## Features

- Grammar and spelling corrections, with a short explanation
- Tone labels and a reading of how the draft sounds
- Clearer, more concise rewrites
- A desktop window for drafting, plus copy and clipboard paste so you can move text to and from other apps
- A `write-it` command for the same three modes

## Architecture

`[Draft]` → `[WriteIt window]` → `[Rust commands]` → `[Ollama]` → `[local model]`

The interface is a Tauri window. The Rust core builds the prompt, calls Ollama's `/api/generate` endpoint, and parses a JSON suggestion. The window talks to that core through Tauri commands.

```mermaid
graph TD
    A[WriteIt window] -->|Draft and mode| B[Tauri command]
    B --> C[write-it-core]
    C -->|Prompt| D[Ollama]
    D --> E[Local model]
    E --> D
    D -->|JSON| C
    C -->|Suggestion| A
```

## Tech stack

- Rust, for the Ollama client, the CLI, and the desktop shell
- Tauri 2 and a small Vite frontend
- Ollama

## Getting started

Install Rust, Node.js, and Ollama. On Debian or Ubuntu the window also needs WebKitGTK, which is already listed by the Tauri [Linux prerequisites](https://tauri.app/start/prerequisites/).

Pull a general model once:

```bash
ollama pull llama3.2
ollama serve
```

Then, from this repository:

```bash
npm install
npm run tauri dev
```

`npm run tauri dev` starts the Vite dev server and opens the WriteIt window. Choose Grammar, Tone, or Rewrite, pick a model, and press Correct (or Ctrl+Enter). Paste clipboard reads the current clipboard into the draft. Copy puts the suggestion back on the clipboard.

To package a `.deb`:

```bash
npm run tauri build
```

### Command line

The same core is available without the window:

```bash
cargo run -p write-it-core -- --list-models
cargo run -p write-it-core -- grammar "He do not know how to coding."
cargo run -p write-it-core -- tone "I am extremely angry that this project is late!"
cargo run -p write-it-core -- rewrite "Due to the fact that there is a storm, we cannot go."
cargo run -p write-it-core -- --demo
```

`--model` and `--url` override the model and the Ollama address. `WRITEIT_MODEL` and `WRITEIT_OLLAMA_URL` do the same when the flags are omitted. The default address is `http://127.0.0.1:11434`.

## Tests

```bash
cargo test -p write-it-core
```
