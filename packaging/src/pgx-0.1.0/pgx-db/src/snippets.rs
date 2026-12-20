//! Pinned SQL snippets loaded from `snippets.toml`.
//!
//! Location: `$XDG_CONFIG_HOME/pgx/snippets.toml` (fallback
//! `~/.config/pgx/snippets.toml`). Shape:
//!
//! ```toml
//! [snippets.count]
//! body = "select count(*) from {table}"
//! description = "row count"
//! ```

use serde::Deserialize;
use std::{collections::HashMap, env, fs, path::PathBuf};

/// One pinned snippet.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Snippet {
    pub body: String,
    #[serde(default)]
    pub description: String,
}

/// Snippet set keyed by name.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Snippets {
    #[serde(default)]
    pub snippets: HashMap<String, Snippet>,
}

impl Snippets {
    /// Load from a file; missing or invalid files yield an empty set.
    pub fn load(path: &PathBuf) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str::<Snippets>(&text).ok())
            .unwrap_or_default()
    }

    /// Default snippets path.
    pub fn default_path() -> Option<PathBuf> {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("pgx").join("snippets.toml"))
    }

    pub fn get(&self, name: &str) -> Option<&Snippet> {
        self.snippets.get(name)
    }

    pub fn is_empty(&self) -> bool {
        self.snippets.is_empty()
    }

    /// Sorted names for the picker.
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.snippets.keys().map(String::as_str).collect();
        names.sort();
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_snippets() {
        let snippets: Snippets = toml::from_str(
            "[snippets.count]\nbody = 'select count(*) from {table}'\ndescription = 'row count'\n",
        )
        .expect("valid");
        assert_eq!(snippets.names(), vec!["count"]);
        assert_eq!(
            snippets.get("count").map(|s| s.body.as_str()),
            Some("select count(*) from {table}")
        );
    }

    #[test]
    fn description_is_optional() {
        let snippets: Snippets =
            toml::from_str("[snippets.x]\nbody = 'select 1'\n").expect("valid");
        assert_eq!(snippets.get("x").map(|s| s.description.as_str()), Some(""));
    }

    #[test]
    fn empty_table_is_ok() {
        let snippets: Snippets = toml::from_str("").expect("empty");
        assert!(snippets.is_empty());
    }

    #[test]
    fn load_missing_file_is_empty() {
        let snippets = Snippets::load(&PathBuf::from("/nonexistent/snippets.toml"));
        assert!(snippets.is_empty());
    }

    #[test]
    fn load_invalid_toml_is_empty() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-snippets-bad-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("snippets.toml");
        fs::write(&path, "not = [valid").unwrap();
        assert!(Snippets::load(&path).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
