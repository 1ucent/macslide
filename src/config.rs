//! Tiny JSON config stored at `%APPDATA%\MacSlide\config.json`.
//!
//! ```json
//! {
//!   "hotkey": "Ctrl+Alt+P"
//! }
//! ```

use std::path::{Path, PathBuf};

use crate::hotkey::{Hotkey, DEFAULT_SPEC};

#[derive(Debug, Clone)]
pub struct Config {
    /// Hotkey spec, e.g. `Ctrl+Alt+P`.
    pub hotkey: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_SPEC.to_string(),
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| {
        PathBuf::from(appdata)
            .join("MacSlide")
            .join("config.json")
    })
}

/// Loads the config, creating the default file on first run. Never fails:
/// broken files fall back to defaults.
pub fn load() -> Config {
    let mut cfg = Config::default();
    let Some(path) = config_path() else {
        return cfg;
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(hotkey) = value.get("hotkey").and_then(|v| v.as_str()) {
                    let trimmed = hotkey.trim();
                    if !trimmed.is_empty() {
                        cfg.hotkey = trimmed.to_string();
                    }
                }
            }
        }
        Err(_) => {
            let _ = write_default(&path);
        }
    }
    cfg
}

/// Loads the config and resolves the hotkey, falling back to the default when
/// the configured spec is invalid.
pub fn load_hotkey() -> Hotkey {
    let cfg = load();
    Hotkey::parse(&cfg.hotkey).unwrap_or_else(|_| Hotkey::default_power_menu())
}

fn write_default(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(
        path,
        "{\n  \"hotkey\": \"Ctrl+Alt+P\"\n}\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let hk = Hotkey::parse(&Config::default().hotkey).unwrap();
        assert_eq!(hk.label, "Ctrl+Alt+P");
    }
}
