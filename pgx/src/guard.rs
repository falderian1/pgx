//! Danger guards: classify SQL before it runs and decide whether to prompt.
//!
//! Conservative by design: when in doubt, treat as safe. The classifier is
//! a light scan (no parser), matching the project's R10 handling.

/// Why a statement was flagged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Danger {
    /// `UPDATE`/`DELETE` without a `WHERE` clause.
    UnqualifiedDml,
    /// `DROP` of any object.
    Drop,
    /// `TRUNCATE`.
    Truncate,
}

/// Classify one statement. `None` means run without prompting.
pub fn classify(sql: &str) -> Option<Danger> {
    let words = keywords(sql);
    let has_update = words.iter().any(|w| w == "update");
    let has_delete = words.iter().any(|w| w == "delete");
    let has_where = words.iter().any(|w| w == "where");
    if (has_update || has_delete) && !has_where {
        return Some(Danger::UnqualifiedDml);
    }
    if words.iter().any(|w| w == "drop") {
        return Some(Danger::Drop);
    }
    if words.iter().any(|w| w == "truncate") {
        return Some(Danger::Truncate);
    }
    None
}

/// True when the statement must be rejected entirely in read-only mode:
/// any write verb or DDL.
pub fn is_write(sql: &str) -> bool {
    const WRITE_VERBS: &[&str] = &[
        "insert", "update", "delete", "drop", "create", "alter", "truncate", "grant", "revoke",
        "copy", "comment", "refresh", "reindex", "vacuum", "analyze", "cluster", "listen",
        "unlisten", "notify", "call", "do",
    ];
    keywords(sql)
        .iter()
        .any(|word| WRITE_VERBS.contains(&word.as_str()))
}

/// Extract lowercased SQL keywords, skipping string literals, quoted
/// identifiers, and comments.
fn keywords(sql: &str) -> Vec<String> {
    let chars: Vec<char> = sql.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                i += 1;
            }
            '-' if chars.get(i + 1) == Some(&'-') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
            }
            ch if ch.is_alphanumeric() || ch == '_' => {
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    current.extend(chars[i].to_lowercase());
                    i += 1;
                }
                words.push(std::mem::take(&mut current));
            }
            _ => i += 1,
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::{Danger, classify, is_write};

    #[test]
    fn select_is_safe() {
        assert_eq!(classify("select * from users"), None);
        assert_eq!(classify("SELECT 1"), None);
    }

    #[test]
    fn update_without_where_is_dangerous() {
        assert_eq!(
            classify("update users set name = 'x'"),
            Some(Danger::UnqualifiedDml)
        );
        assert_eq!(
            classify("UPDATE users SET x = 1"),
            Some(Danger::UnqualifiedDml)
        );
    }

    #[test]
    fn delete_without_where_is_dangerous() {
        assert_eq!(classify("delete from users"), Some(Danger::UnqualifiedDml));
    }

    #[test]
    fn qualified_dml_is_safe() {
        assert_eq!(classify("update users set x = 1 where id = 2"), None);
        assert_eq!(classify("delete from users where id = 2"), None);
    }

    #[test]
    fn drop_and_truncate_are_dangerous() {
        assert_eq!(classify("drop table users"), Some(Danger::Drop));
        assert_eq!(classify("DROP INDEX CONCURRENTLY x"), Some(Danger::Drop));
        assert_eq!(classify("truncate table users"), Some(Danger::Truncate));
    }

    #[test]
    fn keywords_in_strings_do_not_trigger() {
        assert_eq!(classify("select 'drop table users' as note"), None);
        assert_eq!(classify("select 'update' -- truncate\n"), None);
    }

    #[test]
    fn quoted_identifiers_do_not_trigger() {
        assert_eq!(classify("select \"truncate\" from t"), None);
    }

    #[test]
    fn comments_do_not_trigger() {
        assert_eq!(classify("-- drop table x\nselect 1"), None);
        assert_eq!(classify("select 1 /* truncate table y */"), None);
    }

    #[test]
    fn write_detection() {
        assert!(is_write("insert into t values (1)"));
        assert!(is_write("UPDATE t SET x = 1"));
        assert!(is_write("create table t (x int)"));
        assert!(is_write("COPY t FROM STDIN"));
        assert!(!is_write("select * from t"));
        assert!(!is_write("explain select 1"));
        assert!(!is_write("-- just a comment"));
    }
}
