use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// User-editable settings, stored as JSON in the XDG config directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Where the embedded editor window points.
    #[serde(default = "default_url")]
    pub grammarly_url: String,

    /// Preferred global shortcut, in the format the portal expects.
    #[serde(default = "default_shortcut")]
    pub shortcut: String,

    /// Stable id used when registering the shortcut with the portal.
    #[serde(default = "default_shortcut_id")]
    pub shortcut_id: String,
}

fn default_url() -> String {
    // `app.grammarly.com` now redirects to the marketing site; the sign-in
    // page loads the login form (and continues to the editor once signed in).
    "https://www.grammarly.com/signin".to_string()
}

fn default_shortcut() -> String {
    "<Ctrl><Shift>g".to_string()
}

fn default_shortcut_id() -> String {
    "grammarly-bridge-grab".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            grammarly_url: default_url(),
            shortcut: default_shortcut(),
            shortcut_id: default_shortcut_id(),
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("grammarly-bridge").join("config.json"))
    }

    /// Load the config, falling back to defaults when it is missing or broken.
    pub fn load() -> Self {
        match Self::path().and_then(|path| std::fs::read_to_string(path).ok()) {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => Self::default(),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path().context("could not resolve the config directory")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, json)
            .with_context(|| format!("could not write {}", path.display()))?;
        Ok(())
    }
}
