//! Lightweight SQL danger/read-only guard, matching the TUI policy.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Danger {
    UnqualifiedDml,
    Drop,
    Truncate,
}

impl Danger {
    pub fn label(&self) -> &'static str {
        match self {
            Danger::UnqualifiedDml => "UPDATE/DELETE without WHERE",
            Danger::Drop => "DROP statement",
            Danger::Truncate => "TRUNCATE statement",
        }
    }
}

pub fn classify(sql: &str) -> Option<Danger> {
    for statement in pgx_db::splitter::split(sql) {
        let words = keywords(&statement.sql);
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
    }
    None
}

pub fn is_write(sql: &str) -> bool {
    const WRITE_VERBS: &[&str] = &[
        "insert", "update", "delete", "merge", "drop", "create", "alter", "truncate", "grant",
        "revoke", "comment", "refresh", "reindex", "vacuum", "analyze", "cluster", "listen",
        "unlisten", "notify", "call", "do", "lock", "reset", "discard", "set", "copy",
    ];
    pgx_db::splitter::split(sql).into_iter().any(|statement| {
        let words = keywords(&statement.sql);
        let top: Vec<&str> = words
            .iter()
            .filter(|(_, depth)| *depth == 0)
            .map(|(word, _)| word.as_str())
            .collect();
        let verb = main_verb(&top);
        if WRITE_VERBS.contains(&verb) {
            // COPY ... TO is a read-only export; COPY ... FROM writes.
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

pub fn is_schema_ddl(sql: &str) -> bool {
    pgx_db::splitter::split(sql).into_iter().any(|statement| {
        let words = keywords(&statement.sql);
        let top: Vec<&str> = words
            .iter()
            .filter(|(_, depth)| *depth == 0)
            .map(|(word, _)| word.as_str())
            .collect();
        matches!(main_verb(&top), "create" | "alter" | "drop")
    })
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

fn keywords(sql: &str) -> Vec<(String, usize)> {
    let chars: Vec<char> = sql.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '(' => {
                depth += 1;
                flush(&mut current, &mut words, depth);
                i += 1;
            }
            ')' => {
                flush(&mut current, &mut words, depth);
                depth = depth.saturating_sub(1);
                i += 1;
            }
            '\'' => {
                flush(&mut current, &mut words, depth);
                let escaped = i > 0
                    && matches!(chars[i - 1], 'E' | 'e')
                    && (i < 2 || !(chars[i - 2].is_alphanumeric() || chars[i - 2] == '_'));
                i += 1;
                while i < chars.len() {
                    if escaped && chars[i] == '\\' {
                        i = (i + 2).min(chars.len());
                        continue;
                    }
                    if chars[i] == '\'' {
                        if chars.get(i + 1) == Some(&'\'') {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            '"' => {
                flush(&mut current, &mut words, depth);
                i += 1;
                while i < chars.len() {
                    if chars[i] == '"' {
                        if chars.get(i + 1) == Some(&'"') {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            '-' if chars.get(i + 1) == Some(&'-') => {
                flush(&mut current, &mut words, depth);
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                flush(&mut current, &mut words, depth);
                i += 2;
                let mut nesting = 1usize;
                while i + 1 < chars.len() && nesting > 0 {
                    if chars[i] == '/' && chars[i + 1] == '*' {
                        nesting += 1;
                        i += 2;
                    } else if chars[i] == '*' && chars[i + 1] == '/' {
                        nesting -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            '$' => {
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                if chars.get(j) == Some(&'$') {
                    flush(&mut current, &mut words, depth);
                    let tag: String = chars[i..=j].iter().collect();
                    let mut k = j + 1;
                    let tag_chars: Vec<char> = tag.chars().collect();
                    let mut closed = false;
                    while k < chars.len() {
                        if chars[k] == '$'
                            && k + tag_chars.len() <= chars.len()
                            && chars[k..k + tag_chars.len()] == tag_chars[..]
                        {
                            k += tag_chars.len();
                            closed = true;
                            break;
                        }
                        k += 1;
                    }
                    i = if closed { k } else { chars.len() };
                } else {
                    flush(&mut current, &mut words, depth);
                    i += 1;
                }
            }
            c if c.is_alphanumeric() || c == '_' => {
                current.push(c.to_ascii_lowercase());
                i += 1;
            }
            _ => {
                flush(&mut current, &mut words, depth);
                i += 1;
            }
        }
    }
    flush(&mut current, &mut words, depth);
    words
}

fn flush(current: &mut String, out: &mut Vec<(String, usize)>, depth: usize) {
    if !current.is_empty() {
        out.push((std::mem::take(current), depth));
    }
}

#[cfg(test)]
mod tests {
    use super::{Danger, classify, is_write};

    #[test]
    fn guards_match_tui_policy() {
        assert_eq!(classify("delete from t"), Some(Danger::UnqualifiedDml));
        assert_eq!(classify("delete from t where id = 1"), None);
        assert_eq!(classify("drop table t"), Some(Danger::Drop));
        assert!(is_write("insert into t values (1)"));
        assert!(!is_write("select 1"));
    }

    #[test]
    fn identifiers_and_conflict_clauses_are_not_writes_or_danger() {
        assert!(!is_write("select comment, reset from t"));
        assert!(!is_write("show default_transaction_read_only"));
        assert_eq!(
            classify("insert into t values (1) on CONFLICT (id) do update set x = 1"),
            None
        );
        assert_eq!(
            classify("create table c (id int references p(id) on delete cascade)"),
            None
        );
        assert_eq!(
            classify("with gone as (select 1) delete from t"),
            Some(Danger::UnqualifiedDml)
        );
        assert!(!is_write("select $$drop table t$$"));
        assert!(!is_write("select $tag$ update t set x=1 $tag$"));
    }
}
