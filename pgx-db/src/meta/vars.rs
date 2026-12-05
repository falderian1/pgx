//! psql-style variable storage for `\set` / `\unset` and `:var` use.

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Vars {
    values: HashMap<String, String>,
    timing: bool,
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
}
