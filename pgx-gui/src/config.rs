//! GUI preferences persisted to `$XDG_CONFIG_HOME/pgx/gui.toml`.

use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiConfig {
    pub theme: String,
    pub read_only: bool,
    pub confirm_dangerous: bool,
    pub row_numbers: bool,
    pub zebra: bool,
    pub wrap: bool,
    pub autocomplete: bool,
    pub recent_files: Vec<String>,
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            theme: "nightdock".into(),
            read_only: false,
            confirm_dangerous: true,
            row_numbers: false,
            zebra: true,
            wrap: true,
            autocomplete: true,
            recent_files: Vec::new(),
        }
    }
}

impl GuiConfig {
    pub fn path() -> Option<PathBuf> {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("pgx").join("gui.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Self::default();
            }
            Err(error) => {
                eprintln!(
                    "pgx-gui: cannot read {}: {error}; using defaults",
                    path.display()
                );
                return Self::default();
            }
        };
        match toml::from_str(&text) {
            Ok(config) => config,
            Err(error) => {
                let backup = path.with_extension("toml.bak");
                let saved = fs::copy(&path, &backup).is_ok();
                eprintln!(
                    "pgx-gui: invalid {} ({error}); using defaults{}",
                    path.display(),
                    if saved {
                        format!(", previous file saved to {}", backup.display())
                    } else {
                        String::new()
                    }
                );
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        let text = toml::to_string_pretty(self).map_err(|error| error.to_string())?;
        fs::write(&path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    pub fn remember_file(&mut self, path: &str) {
        let path = fs::canonicalize(path)
            .map(|full| full.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_owned());
        self.recent_files.retain(|existing| existing != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(12);
        if let Err(error) = self.save() {
            eprintln!("pgx-gui: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::GuiConfig;

    #[test]
    fn defaults_and_round_trip() {
        let mut config = GuiConfig::default();
        config.recent_files.push("/tmp/query.sql".into());
        let text = toml::to_string_pretty(&config).expect("serialize");
        let parsed: GuiConfig = toml::from_str(&text).expect("parse");
        assert_eq!(parsed, config);
        assert!(parsed.confirm_dangerous);
        assert!(parsed.autocomplete);
    }
}
