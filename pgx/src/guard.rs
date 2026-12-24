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

/// Classify one or more statements. `None` means run without prompting.
pub fn classify(sql: &str) -> Option<Danger> {
    let statements = pgx_db::splitter::split(sql);
    if statements.is_empty() {
        return None;
    }
    for statement in statements {
        if let Some(danger) = classify_statement(&statement.sql) {
            return Some(danger);
        }
    }
    None
}

fn classify_statement(sql: &str) -> Option<Danger> {
    let words = keywords_with_depth(sql);
    let top: Vec<&str> = words
        .iter()
        .filter(|(_, depth)| *depth == 0)
        .map(|(word, _)| word.as_str())
        .collect();
    let verb = main_verb(&top);
    let has_where = top.contains(&"where");
    if matches!(verb, "update" | "merge" | "delete") && !has_where {
        return Some(Danger::UnqualifiedDml);
    }
    if verb == "drop" {
        return Some(Danger::Drop);
    }
    if verb == "truncate" {
        return Some(Danger::Truncate);
    }
    None
}

fn main_verb<'a>(top: &'a [&'a str]) -> &'a str {
    if top.first().copied() == Some("with") {
        top.iter()
            .copied()
            .find(|word| matches!(*word, "select" | "insert" | "update" | "delete" | "merge"))
            .or_else(|| top.first().copied())
            .unwrap_or("")
    } else {
        top.first().copied().unwrap_or("")
    }
}

/// True when the statement must be rejected entirely in read-only mode:
/// any write verb or DDL, plus session GUCs that would disable read-only.
pub fn is_write(sql: &str) -> bool {
    const WRITE_VERBS: &[&str] = &[
        "insert", "update", "delete", "merge", "drop", "create", "alter", "truncate", "grant",
        "revoke", "comment", "refresh", "reindex", "vacuum", "analyze", "cluster", "listen",
        "unlisten", "notify", "call", "do", "lock", "reset", "discard", "copy",
    ];
    pgx_db::splitter::split(sql).into_iter().any(|statement| {
        let words = keywords_with_depth(&statement.sql);
        let top: Vec<&str> = words
            .iter()
            .filter(|(_, depth)| *depth == 0)
            .map(|(word, _)| word.as_str())
            .collect();
        let verb = main_verb(&top);
        if WRITE_VERBS.contains(&verb) {
            if verb == "copy" {
                return top.contains(&"from");
            }
            return true;
        }
        if verb == "select" && top.contains(&"into") {
            return true;
        }
        if top.contains(&"set_config") {
            return true;
        }
        let lower = statement.sql.to_ascii_lowercase();
        if lower.contains("default_transaction_read_only")
            && matches!(verb, "set" | "reset" | "alter" | "discard")
        {
            return true;
        }
        if lower.contains("session characteristics")
            && lower.contains("read write")
            && matches!(verb, "set" | "alter")
        {
            return true;
        }
        false
    })
}

/// True when the first statement starts with EXPLAIN (comments skipped).
pub fn is_explain(sql: &str) -> bool {
    pgx_db::splitter::split(sql)
        .first()
        .is_some_and(|statement| {
            keywords_with_depth(&statement.sql)
                .into_iter()
                .find(|(_, depth)| *depth == 0)
                .is_some_and(|(word, _)| word == "explain")
        })
}

/// True when any statement starts with DDL that can change catalog objects
/// (tables, views, columns, functions...), so completion should refresh.
pub fn is_schema_ddl(sql: &str) -> bool {
    pgx_db::splitter::split(sql).into_iter().any(|statement| {
        keywords_with_depth(&statement.sql)
            .into_iter()
            .find(|(_, depth)| *depth == 0)
            .is_some_and(|(word, _)| matches!(word.as_str(), "create" | "alter" | "drop"))
    })
}

/// Extract lowercased SQL keywords with parenthesis depth, skipping string
/// literals, quoted identifiers, dollar quotes, and nested comments.
fn keywords_with_depth(sql: &str) -> Vec<(String, usize)> {
    let chars: Vec<char> = sql.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '(' => {
                depth += 1;
                i += 1;
            }
            ')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            '\'' => {
                let escaped = i > 0
                    && matches!(chars[i - 1], 'E' | 'e')
                    && (i < 2 || !is_word_char(chars[i - 2]));
                i += 1;
                while i < chars.len() {
                    if escaped && chars[i] == '\\' {
                        i = (i + 2).min(chars.len());
                        continue;
                    }
                    if chars[i] == '\'' {
                        if chars.get(i + 1) == Some(&'\'') {
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            '"' => {
                i += 1;
                while i < chars.len() {
                    if chars[i] == '"' {
                        if chars.get(i + 1) == Some(&'"') {
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            '-' if chars.get(i + 1) == Some(&'-') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i = skip_block_comment(&chars, i + 2);
            }
            '$' => {
                if let Some(next) = skip_dollar_quote(&chars, i) {
                    i = next;
                } else {
                    i += 1;
                }
            }
            ch if ch.is_alphanumeric() || ch == '_' => {
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    current.extend(chars[i].to_lowercase());
                    i += 1;
                }
                words.push((std::mem::take(&mut current), depth));
            }
            _ => i += 1,
        }
    }
    words
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn skip_block_comment(chars: &[char], mut i: usize) -> usize {
    let mut depth = 1;
    while i < chars.len() {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            depth += 1;
            i += 2;
        } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    i
}

fn skip_dollar_quote(chars: &[char], start: usize) -> Option<usize> {
    let mut j = start + 1;
    if j < chars.len() && chars[j] == '$' {
        let tag_end = j + 1;
        return Some(skip_to_tag(chars, tag_end, "$$"));
    }
    if !chars
        .get(j)
        .is_some_and(|ch| ch.is_ascii_alphabetic() || *ch == '_')
    {
        return None;
    }
    j += 1;
    while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        j += 1;
    }
    if chars.get(j) != Some(&'$') {
        return None;
    }
    let tag: String = chars[start..=j].iter().collect();
    Some(skip_to_tag(chars, j + 1, &tag))
}

fn skip_to_tag(chars: &[char], mut i: usize, tag: &str) -> usize {
    let tag_chars: Vec<char> = tag.chars().collect();
    while i < chars.len() {
        if chars[i] == '$' && chars.get(i..i + tag_chars.len()) == Some(tag_chars.as_slice()) {
            return i + tag_chars.len();
        }
        i += 1;
    }
    chars.len()
}

#[cfg(test)]
mod tests {
    use super::{Danger, classify, is_explain, is_schema_ddl, is_write};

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
        assert!(is_write(
            "merge into t using s on t.id = s.id when matched then delete"
        ));
        assert!(is_write("select * into t from s"));
        assert!(is_write("SELECT $$'$$; DROP TABLE x;"));
        assert!(!is_write("select * from t"));
        assert!(!is_write("explain select 1"));
        assert!(!is_write("-- just a comment"));
        assert!(!is_write("select $$drop table x$$"));
        assert!(!is_write("select 1 /* /* */ delete from t */"));
        assert!(is_write("SET default_transaction_read_only = off"));
        assert!(is_write(
            "select set_config('default_transaction_read_only','off',false)"
        ));
        assert!(is_write("RESET ALL"));
        assert!(is_write(
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE"
        ));
        assert!(!is_write("SET search_path TO public"));
        assert!(!is_write("COPY (SELECT 1) TO STDOUT"));
    }

    #[test]
    fn explain_detection_requires_leading_explain_keyword() {
        assert!(is_explain("EXPLAIN SELECT 1"));
        assert!(is_explain("explain (analyze, buffers) select 1"));
        assert!(is_explain("-- note\nEXPLAIN ANALYZE SELECT 1"));
        assert!(!is_explain("select 'cost=1.2'"));
        assert!(!is_explain("select 'explain select 1'"));
        assert!(!is_explain("with x as (select 1) select * from x"));
        assert!(!is_explain(""));
    }

    #[test]
    fn schema_ddl_detection_ignores_strings_comments_and_dml() {
        assert!(is_schema_ddl("create table t (x int)"));
        assert!(is_schema_ddl("DROP TABLE users;"));
        assert!(is_schema_ddl("alter table users add column y int"));
        assert!(is_schema_ddl("-- migrate\nCREATE VIEW v AS SELECT 1"));
        assert!(is_schema_ddl("select 1; drop table t"));
        assert!(!is_schema_ddl("select * from t"));
        assert!(!is_schema_ddl("update t set x = 1"));
        assert!(!is_schema_ddl("select 'drop table t'"));
        assert!(!is_schema_ddl("select $$create table t$$"));
        assert!(!is_schema_ddl("insert into t values (1)"));
        assert!(!is_schema_ddl("truncate t"));
    }

    #[test]
    fn nested_where_does_not_qualify_dml() {
        assert_eq!(
            classify("UPDATE t SET x = (SELECT 1 WHERE false)"),
            Some(Danger::UnqualifiedDml)
        );
        assert_eq!(
            classify("DELETE FROM t USING (SELECT 1 WHERE true) s"),
            Some(Danger::UnqualifiedDml)
        );
        assert_eq!(classify("UPDATE t SET x = (SELECT 1) WHERE id = 1"), None);
    }

    #[test]
    fn dollar_quotes_and_nested_comments_do_not_hide_writes() {
        assert_eq!(
            classify("UPDATE t SET x = $$where$$"),
            Some(Danger::UnqualifiedDml)
        );
        assert_eq!(
            classify("UPDATE a SET x=1; DELETE FROM b WHERE id=1"),
            Some(Danger::UnqualifiedDml)
        );
        assert_eq!(classify("SELECT $$'$$; DROP TABLE x;"), Some(Danger::Drop));
        assert_eq!(classify("SELECT 1 /* /* */ DELETE FROM t */"), None);
        assert_eq!(classify("SELECT $$drop table x$$"), None);
        assert_eq!(classify("SELECT E'it\\'s drop'"), None);
    }
}
