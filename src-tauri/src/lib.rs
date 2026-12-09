use serde::Serialize;
use write_it_core::{Mode, OllamaClient, DEFAULT_OLLAMA_URL};

#[derive(Serialize)]
struct Analysis {
    original: String,
    corrected: String,
    explanation: String,
    tone: String,
}

#[tauri::command]
async fn list_models(base_url: Option<String>) -> Result<Vec<String>, String> {
    let client = client_from(base_url)?;
    client.list_models().await.map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn analyze(
    text: String,
    mode: String,
    model: String,
    base_url: Option<String>,
) -> Result<Analysis, String> {
    let mode = Mode::parse(&mode).ok_or_else(|| format!("Unknown mode: {mode}"))?;
    let client = client_from(base_url)?;
    let result = client
        .generate(&model, &text, mode)
        .await
        .map_err(|error| format!("{error:#}"))?;
    Ok(Analysis {
        original: result.original,
        corrected: result.corrected,
        explanation: result.explanation,
        tone: result.tone,
    })
}

fn client_from(base_url: Option<String>) -> Result<OllamaClient, String> {
    let url = base_url
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string());
    OllamaClient::new(url).map_err(|error| format!("{error:#}"))
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![list_models, analyze])
        .run(tauri::generate_context!())
        .expect("WriteIt failed to start");
}
