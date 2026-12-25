//! GUI preferences persisted to `$XDG_CONFIG_HOME/pgx/gui.toml`.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, env, fs, path::PathBuf};

/// One persisted editor tab in a GUI session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GuiSessionTab {
    pub name: String,
    pub sql: String,
    pub saved_sql: String,
    pub cursor: usize,
    pub path: Option<String>,
}

/// Per-connection GUI UI state restored on connect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GuiSession {
    pub tabs: Vec<GuiSessionTab>,
    pub active_tab: usize,
    pub last_sql: String,
    pub history_selected: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiConfig {
    pub theme: String,
    pub custom_theme: Option<String>,
    pub read_only: bool,
    pub confirm_dangerous: bool,
    pub row_numbers: bool,
    pub zebra: bool,
    pub wrap: bool,
    pub autocomplete: bool,
    pub compact: bool,
    pub recent_files: Vec<String>,
    /// Persisted result-grid column widths keyed by `col1|col2|...`.
    pub column_widths: BTreeMap<String, Vec<f32>>,
    /// Persisted hidden result-grid column indexes keyed by `col1|col2|...`.
    pub hidden_columns: BTreeMap<String, Vec<usize>>,
    /// Persisted frozen leading column count keyed by `col1|col2|...`.
    pub frozen_columns: BTreeMap<String, usize>,
    /// Keymap overrides keyed by action id -> key tokens (e.g. "Ctrl+S").
    pub keymap_overrides: BTreeMap<String, Vec<String>>,
    /// Server-side session restore keyed by connection identity.
    pub sessions: BTreeMap<String, GuiSession>,
    /// Selected design direction (beacon/atrium/velvet/custom).
    pub design: String,
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            theme: "nightdock".into(),
            custom_theme: None,
            read_only: false,
            confirm_dangerous: true,
            row_numbers: false,
            zebra: true,
            wrap: true,
            autocomplete: true,
            compact: false,
            recent_files: Vec::new(),
            column_widths: BTreeMap::new(),
            hidden_columns: BTreeMap::new(),
            frozen_columns: BTreeMap::new(),
            keymap_overrides: BTreeMap::new(),
            sessions: BTreeMap::new(),
            design: "custom".into(),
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
        config
            .column_widths
            .insert("id|name".into(), vec![80.0, 220.0]);
        config.hidden_columns.insert("id|name".into(), vec![1]);
        config.frozen_columns.insert("id|name".into(), 1);
        let text = toml::to_string_pretty(&config).expect("serialize");
        let parsed: GuiConfig = toml::from_str(&text).expect("parse");
        assert_eq!(parsed, config);
        assert!(parsed.confirm_dangerous);
        assert!(parsed.autocomplete);
    }
}
