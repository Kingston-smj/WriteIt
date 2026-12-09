use std::time::Duration;

use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
const MAX_CHARS: usize = 12_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Grammar,
    Tone,
    Rewrite,
}

impl Mode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "grammar" => Some(Self::Grammar),
            "tone" => Some(Self::Tone),
            "rewrite" => Some(Self::Rewrite),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Grammar => "grammar",
            Self::Tone => "tone",
            Self::Rewrite => "rewrite",
        }
    }

    pub fn action_label(self) -> &'static str {
        match self {
            Self::Grammar => "Correct",
            Self::Tone => "Analyze tone",
            Self::Rewrite => "Rewrite",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CorrectionResult {
    #[serde(default)]
    pub original: String,
    #[serde(default)]
    pub corrected: String,
    #[serde(default)]
    pub explanation: String,
    #[serde(default)]
    pub tone: String,
}

#[derive(Serialize)]
struct OllamaRequest<'a> {
    model: &'a str,
    prompt: String,
    stream: bool,
    format: &'a str,
}

#[derive(Deserialize)]
struct OllamaResponse {
    response: String,
}

pub struct OllamaClient {
    client: Client,
    base_url: String,
}

impl OllamaClient {
    pub fn new(base_url: impl Into<String>) -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(180))
            .build()
            .context("Failed to build HTTP client")?;
        Ok(Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn list_models(&self) -> Result<Vec<String>> {
        let response = self
            .client
            .get(format!("{}/api/tags", self.base_url))
            .send()
            .await
            .context("Could not reach Ollama. Start it with `ollama serve`, then pull a model.")?;

        let status = response.status();
        let body: serde_json::Value = response.json().await.context("Ollama returned an unreadable model list")?;
        if !status.is_success() {
            bail!("Ollama returned {status} while listing models");
        }

        let mut names = Vec::new();
        if let Some(models) = body["models"].as_array() {
            for model in models {
                if let Some(name) = model["name"].as_str() {
                    if !name.is_empty() {
                        names.push(name.to_string());
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub async fn generate(&self, model: &str, text: &str, mode: Mode) -> Result<CorrectionResult> {
        let text = text.trim();
        if text.is_empty() {
            bail!("Enter some text first.");
        }
        let chars = text.chars().count();
        if chars > MAX_CHARS {
            bail!("That draft is {chars} characters. Keep it under {MAX_CHARS}.");
        }
        if model.trim().is_empty() {
            bail!("Choose an Ollama model first.");
        }

        let request_body = OllamaRequest {
            model,
            prompt: build_prompt(mode, text),
            stream: false,
            format: "json",
        };

        let response = self
            .client
            .post(format!("{}/api/generate", self.base_url))
            .json(&request_body)
            .send()
            .await
            .context("The request to Ollama failed. Check that it is still running.")?;

        let status = response.status();
        let body = response.text().await.context("Ollama returned an unreadable body")?;
        if !status.is_success() {
            bail!("Ollama returned {status}: {body}");
        }

        let parsed: OllamaResponse = serde_json::from_str(&body)
            .with_context(|| format!("Ollama returned an unexpected payload: {body}"))?;
        let mut result = parse_correction(&parsed.response)?;
        if result.original.trim().is_empty() {
            result.original = text.to_string();
        }
        if result.corrected.trim().is_empty() {
            if mode == Mode::Tone {
                result.corrected = text.to_string();
            } else {
                bail!("The model returned no rewritten text.");
            }
        }
        if result.corrected.trim().is_empty()
            && result.explanation.trim().is_empty()
            && result.tone.trim().is_empty()
        {
            bail!("The model returned an empty suggestion.");
        }
        Ok(result)
    }
}

pub fn build_prompt(mode: Mode, text: &str) -> String {
    let instruction = match mode {
        Mode::Grammar => {
            "Act as a professional editor. Correct the text for grammar and spelling while preserving the author's meaning. Set tone to \"Corrected\"."
        }
        Mode::Tone => {
            "Analyze the tone of the text. Leave corrected identical to the original. Put the analysis in explanation, and put a short tone label in tone (for example: formal, angry, warm, hesitant)."
        }
        Mode::Rewrite => {
            "Rewrite the text so it is clearer and more concise without changing the meaning. Set tone to \"Concise\"."
        }
    };

    format!(
        "{instruction}\n\
         Return only a JSON object with the string keys original, corrected, explanation, and tone.\n\
         \n\
         Text:\n\
         {text}"
    )
}

pub fn parse_correction(raw: &str) -> Result<CorrectionResult> {
    let trimmed = raw.trim();
    let json = trimmed
        .find('{')
        .and_then(|start| trimmed.rfind('}').map(|end| &trimmed[start..=end]))
        .unwrap_or(trimmed);
    serde_json::from_str(json).context("The model did not return the expected JSON object")
}

pub fn model_matches(installed: &str, requested: &str) -> bool {
    let installed = installed.trim();
    let requested = requested.trim();
    if installed.is_empty() || requested.is_empty() {
        return false;
    }
    installed == requested
        || installed
            .split(':')
            .next()
            .map(|base| base == requested)
            .unwrap_or(false)
        || installed.starts_with(&format!("{requested}:"))
}

/// Prefer a general chat model over embedding or coder-only tags when the user has not chosen one.
pub fn prefer_model(models: &[String]) -> Option<String> {
    const HINTS: &[&str] = &["llama3", "mistral", "gemma", "qwen", "phi"];
    let usable = models.iter().filter(|name| !name.to_lowercase().contains("embed"));
    for hint in HINTS {
        if let Some(name) = usable.clone().find(|name| name.to_lowercase().contains(hint)) {
            return Some(name.clone());
        }
    }
    usable.cloned().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json() {
        let raw = "```json\n{\"original\":\"a\",\"corrected\":\"b\",\"explanation\":\"fix\",\"tone\":\"Corrected\"}\n```";
        let result = parse_correction(raw).unwrap();
        assert_eq!(result.corrected, "b");
        assert_eq!(result.tone, "Corrected");
    }

    #[test]
    fn parses_json_with_preamble() {
        let raw = "Here you go: {\"corrected\":\"Clearer.\",\"explanation\":\"Shorter\",\"tone\":\"Concise\"}";
        let result = parse_correction(raw).unwrap();
        assert_eq!(result.corrected, "Clearer.");
        assert!(result.original.is_empty());
    }

    #[test]
    fn model_match_accepts_tag_suffix() {
        assert!(model_matches("llama3.2:latest", "llama3.2"));
        assert!(model_matches("llama3.2:latest", "llama3.2:latest"));
        assert!(!model_matches("llama3.2:latest", "mistral"));
        assert!(!model_matches("", "llama3.2"));
    }

    #[test]
    fn prefers_a_general_model() {
        let models = vec![
            "nomic-embed-text:latest".into(),
            "qwen2.5-coder:14b".into(),
            "llama3.2:latest".into(),
        ];
        assert_eq!(prefer_model(&models).as_deref(), Some("llama3.2:latest"));
    }

    #[test]
    fn grammar_prompt_asks_for_the_four_fields() {
        let prompt = build_prompt(Mode::Grammar, "He go home.");
        assert!(prompt.contains("original"));
        assert!(prompt.contains("corrected"));
        assert!(prompt.contains("explanation"));
        assert!(prompt.contains("tone"));
        assert!(prompt.contains("He go home."));
    }
}
