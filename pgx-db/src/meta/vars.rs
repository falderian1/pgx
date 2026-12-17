//! psql-style variable storage for `\set` / `\unset` and `:var` use.

use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Vars {
    values: HashMap<String, String>,
    timing: bool,
    pset_format: String,
    pset_null: String,
    pset_border: u8,
}

impl Default for Vars {
    fn default() -> Self {
        Self {
            values: HashMap::new(),
            timing: false,
            pset_format: "aligned".into(),
            pset_null: "null".into(),
            pset_border: 1,
        }
    }
}

impl Vars {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn as_map(&self) -> HashMap<String, String> {
        self.values.clone()
    }

    /// Apply `\set name value` or bare `\set name`. Returns false when the
    /// arguments are malformed.
    pub fn set(&mut self, args: &[String]) -> Result<(), String> {
        match args {
            [] => Err("\\set requires a name".into()),
            [name] => {
                self.values.insert(name.clone(), String::new());
                Ok(())
            }
            [name, rest @ ..] => {
                self.values.insert(name.clone(), rest.join(" "));
                Ok(())
            }
        }
    }

    pub fn unset(&mut self, args: &[String]) -> Result<(), String> {
        match args {
            [] => Err("\\unset requires a name".into()),
            [name] => {
                self.values.remove(name);
                Ok(())
            }
            _ => Err("\\unset takes exactly one name".into()),
        }
    }

    pub fn set_timing(&mut self, enabled: bool) {
        self.timing = enabled;
    }

    pub fn timing(&self) -> bool {
        self.timing
    }

    pub fn pset_format(&self) -> &str {
        &self.pset_format
    }

    pub fn pset_null(&self) -> &str {
        &self.pset_null
    }

    pub fn pset_border(&self) -> u8 {
        self.pset_border
    }

    /// Apply `\pset name value` for the supported display options.
    pub fn set_pset(&mut self, name: &str, value: Option<&str>) -> Result<String, String> {
        let Some(value) = value else {
            return Err(format!("\\pset {name} requires a value"));
        };
        match name.to_ascii_lowercase().as_str() {
            "format" => {
                let format = value.to_ascii_lowercase();
                if !matches!(
                    format.as_str(),
                    "aligned"
                        | "unaligned"
                        | "csv"
                        | "tsv"
                        | "json"
                        | "ndjson"
                        | "markdown"
                        | "sql"
                ) {
                    return Err(format!("\\pset format: unknown format '{value}'"));
                }
                self.pset_format = format;
            }
            "null" => self.pset_null = value.to_owned(),
            "border" => {
                let border = value
                    .parse::<u8>()
                    .map_err(|_| "\\pset border: expected 0, 1 or 2".to_owned())?;
                if border > 2 {
                    return Err("\\pset border: expected 0, 1 or 2".into());
                }
                self.pset_border = border;
            }
            other => return Err(format!("\\pset: unknown option '{other}'")),
        }
        Ok(format!("{name} = {value}"))
    }
}

#[cfg(test)]
mod tests {
    use super::Vars;

    #[test]
    fn set_and_unset() {
        let mut vars = Vars::default();
        vars.set(&["rel".into(), "users".into()]).unwrap();
        assert_eq!(vars.get("rel"), Some("users"));
        vars.unset(&["rel".into()]).unwrap();
        assert_eq!(vars.get("rel"), None);
    }

    #[test]
    fn bare_set_is_empty_string() {
        let mut vars = Vars::default();
        vars.set(&["flag".into()]).unwrap();
        assert_eq!(vars.get("flag"), Some(""));
    }

    #[test]
    fn set_joins_extra_args() {
        let mut vars = Vars::default();
        vars.set(&["x".into(), "a".into(), "b".into()]).unwrap();
        assert_eq!(vars.get("x"), Some("a b"));
    }

    #[test]
    fn missing_name_is_an_error() {
        let mut vars = Vars::default();
        assert!(vars.set(&[]).is_err());
        assert!(vars.unset(&[]).is_err());
        assert!(vars.unset(&["a".into(), "b".into()]).is_err());
    }

    #[test]
    fn timing_toggle() {
        let mut vars = Vars::default();
        assert!(!vars.timing());
        vars.set_timing(true);
        assert!(vars.timing());
    }

    #[test]
    fn pset_sets_format_null_and_border() {
        let mut vars = Vars::default();
        assert_eq!(vars.pset_format(), "aligned");
        assert_eq!(vars.pset_null(), "null");
        assert_eq!(vars.pset_border(), 1);
        assert!(vars.set_pset("format", Some("csv")).is_ok());
        assert!(vars.set_pset("null", Some("∅")).is_ok());
        assert!(vars.set_pset("border", Some("2")).is_ok());
        assert_eq!(vars.pset_format(), "csv");
        assert_eq!(vars.pset_null(), "∅");
        assert_eq!(vars.pset_border(), 2);
    }

    #[test]
    fn pset_rejects_invalid_options_and_values() {
        let mut vars = Vars::default();
        assert!(vars.set_pset("format", Some("bogus")).is_err());
        assert!(vars.set_pset("border", Some("3")).is_err());
        assert!(vars.set_pset("border", Some("x")).is_err());
        assert!(vars.set_pset("null", None).is_err());
        assert!(vars.set_pset("unknown", Some("x")).is_err());
        assert_eq!(vars.pset_format(), "aligned");
    }
}
