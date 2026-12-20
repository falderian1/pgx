use serde::Deserialize;
use std::{env, fs, path::PathBuf};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: String,
    pub tree_width: f32,
    #[serde(alias = "editor_height")]
    pub editor_width: f32,
    pub confirm_dangerous: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "vscode".into(),
            tree_width: 0.20,
            editor_width: 0.50,
            confirm_dangerous: true,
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
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| toml::from_str::<Config>(&text).ok())
            .unwrap_or_default()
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
        assert_eq!(config.editor_width, 0.5);
    }

    #[test]
    fn old_editor_height_key_is_still_read_as_editor_width() {
        let config: Config = toml::from_str("editor_height = 0.6\n").expect("legacy config");
        assert_eq!(config.editor_width, 0.6);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let config: Config = toml::from_str("theme = 'petrol'").expect("partial config");
        assert_eq!(config.tree_width, Config::default().tree_width);
        assert_eq!(config.editor_width, 0.5);
    }

    #[test]
    fn invalid_toml_falls_back() {
        let config: Result<Config, _> = toml::from_str("not = [valid");
        assert!(config.is_err());
    }
}
