use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

/// One persisted editor tab in a connection session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SessionTab {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub cursor: usize,
    #[serde(default)]
    pub path: Option<String>,
}

/// Per-connection UI state restored on connect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionSnapshot {
    pub tabs: Vec<SessionTab>,
    pub active_tab: usize,
    pub tree_width: Option<f32>,
    #[serde(default, alias = "editor_width")]
    pub editor_height: Option<f32>,
    pub last_query: Option<String>,
    pub history_selected: usize,
    pub history_top: usize,
    /// Session `\x` expanded display mode.
    pub expanded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: String,
    pub tree_width: f32,
    #[serde(alias = "editor_width")]
    pub editor_height: f32,
    pub confirm_dangerous: bool,
    pub read_only: bool,
    pub zebra: bool,
    pub row_numbers: bool,
    pub casual: bool,
    /// Hide the contextual hint bar for dense layouts.
    #[serde(default)]
    pub compact: bool,
    /// Hide the schema sidebar.
    #[serde(default)]
    pub tree_hidden: bool,
    /// Name of the last successfully used saved connection.
    pub last_connection: Option<String>,
    /// Persisted result-grid column widths keyed by normalized query hash.
    pub column_widths: BTreeMap<String, Vec<usize>>,
    /// Custom theme imported from TOML or edited via palette editor.
    pub custom_theme: Option<pgx_ui::theme::Theme>,
    /// Per-connection restored UI session keyed by connection identity.
    pub sessions: BTreeMap<String, SessionSnapshot>,
    /// Most recently used export directories (newest last).
    pub recent_export_dirs: Vec<String>,
    /// Recently opened SQL files (newest first).
    #[serde(default)]
    pub recent_files: Vec<String>,
    /// Editor keymap overrides: stable command id -> serialized key tokens.
    pub keymap_overrides: BTreeMap<String, Vec<String>>,
    /// Optional feature-flagged syntax hints in the editor.
    pub syntax_hints: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "vscode".into(),
            tree_width: 0.20,
            editor_height: 0.50,
            confirm_dangerous: true,
            read_only: false,
            zebra: false,
            row_numbers: false,
            casual: true,
            compact: false,
            tree_hidden: false,
            last_connection: None,
            column_widths: BTreeMap::new(),
            custom_theme: None,
            sessions: BTreeMap::new(),
            recent_export_dirs: Vec::new(),
            recent_files: Vec::new(),
            keymap_overrides: BTreeMap::new(),
            syntax_hints: false,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".config"))
            })?;
        Some(base.join("pgx").join("config.toml"))
    }

    pub fn load() -> Self {
        Self::path()
            .map(|path| Self::load_from_path(&path))
            .unwrap_or_default()
    }

    pub fn load_from_path(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str::<Config>(&text).ok())
            .unwrap_or_default()
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        let text = toml::to_string_pretty(self).map_err(|error| error.to_string())?;
        fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn parses_config_values() {
        let config: Config =
            toml::from_str("theme = 'petrol'\ntree_width = 0.3\neditor_width = 0.5\n")
                .expect("valid config");
        assert_eq!(config.theme, "petrol");
        assert_eq!(config.tree_width, 0.3);
        assert_eq!(config.editor_height, 0.5);
    }

    #[test]
    fn old_editor_width_key_is_still_read_as_editor_height() {
        let config: Config = toml::from_str("editor_width = 0.6\n").expect("legacy config");
        assert_eq!(config.editor_height, 0.6);
        let config: Config = toml::from_str("editor_height = 0.7\n").expect("new config");
        assert_eq!(config.editor_height, 0.7);
    }

    #[test]
    fn parses_new_settings_fields() {
        let config: Config = toml::from_str(
            "confirm_dangerous = false\nread_only = true\nzebra = true\nrow_numbers = true\ncasual = false\ncompact = true\n",
        )
        .expect("valid config");
        assert!(!config.confirm_dangerous);
        assert!(config.read_only);
        assert!(config.zebra);
        assert!(config.row_numbers);
        assert!(!config.casual);
        assert!(config.compact);
    }

    #[test]
    fn saves_and_loads_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-config-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = dir.join("pgx").join("config.toml");
        let config = Config {
            theme: "nord".into(),
            tree_width: 0.31,
            editor_height: 0.62,
            confirm_dangerous: false,
            read_only: true,
            zebra: true,
            row_numbers: true,
            casual: true,
            compact: true,
            tree_hidden: false,
            last_connection: Some("dev".into()),
            column_widths: std::collections::BTreeMap::from([("abc".into(), vec![12, 20])]),
            custom_theme: Some(pgx_ui::theme::Theme::builtin("nord")),
            sessions: std::collections::BTreeMap::from([(
                "u@h:5432/db?sslmode=prefer".into(),
                super::SessionSnapshot {
                    tabs: vec![super::SessionTab {
                        name: "q.sql".into(),
                        text: "select 1".into(),
                        cursor: 3,
                        path: Some("/tmp/q.sql".into()),
                    }],
                    active_tab: 0,
                    tree_width: Some(0.25),
                    editor_height: Some(0.55),
                    last_query: Some("select 1".into()),
                    history_selected: 2,
                    history_top: 1,
                    expanded: true,
                },
            )]),
            recent_export_dirs: vec!["/tmp".into()],
            recent_files: vec!["/tmp/query.sql".into()],
            keymap_overrides: std::collections::BTreeMap::from([(
                "undo".into(),
                vec!["ctrl:z".into()],
            )]),
            syntax_hints: true,
        };
        config.save_to_path(&path).expect("save config");
        let loaded = Config::load_from_path(&path);
        assert_eq!(loaded, config);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let config: Config = toml::from_str("theme = 'petrol'").expect("partial config");
        assert_eq!(config.tree_width, Config::default().tree_width);
        assert_eq!(config.editor_height, 0.5);
    }

    #[test]
    fn invalid_toml_falls_back() {
        let config: Result<Config, _> = toml::from_str("not = [valid");
        assert!(config.is_err());
    }
}
