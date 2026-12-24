//! Saved SQL/meta macros, stored locally in `$XDG_CONFIG_HOME/pgx/macros.toml`.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Macro {
    pub body: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macros {
    #[serde(default)]
    pub macros: BTreeMap<String, Macro>,
}

impl Macros {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str::<Macros>(&text).ok())
            .unwrap_or_default()
    }

    pub fn default_path() -> Option<PathBuf> {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("pgx").join("macros.toml"))
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        let text = toml::to_string_pretty(self).map_err(|error| error.to_string())?;
        fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    pub fn get(&self, name: &str) -> Option<&Macro> {
        self.macros.get(name)
    }

    pub fn upsert(&mut self, name: &str, body: &str, description: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty()
            || !name
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        {
            return Err("macro name: letters, digits, - _ . only".into());
        }
        self.macros.insert(
            name.to_owned(),
            Macro {
                body: body.to_owned(),
                description: description.to_owned(),
            },
        );
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.macros.remove(name).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.macros.is_empty()
    }

    pub fn names(&self) -> Vec<String> {
        self.macros.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Macros;

    #[test]
    fn macro_roundtrip_and_validation() {
        let dir = std::env::temp_dir().join(format!("pgx-macros-{}", std::process::id()));
        let path = dir.join("macros.toml");
        let mut macros = Macros::default();
        assert!(macros.upsert("bad name", "select 1", "").is_err());
        macros
            .upsert("daily", "select 1;\nselect 2;", "two queries")
            .unwrap();
        macros.save_to_path(&path).unwrap();
        let loaded = Macros::load(&path);
        assert_eq!(loaded.get("daily").unwrap().body, "select 1;\nselect 2;");
        assert_eq!(loaded.names(), vec!["daily"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
