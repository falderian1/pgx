//! Optional feature-flagged syntax hints (no parser; clause heuristics).

/// Suggest the next clause for simple statements when enabled in config.
pub fn hint(text_before_cursor: &str) -> Option<&'static str> {
    let trimmed = text_before_cursor.trim_end();
    if trimmed.is_empty() {
        return Some("SELECT ...");
    }
    if !text_before_cursor.ends_with(char::is_whitespace) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    // Ignore strings/comments crudely: only inspect the last statement.
    let last = lower.rsplit(';').next().unwrap_or(&lower).trim();
    if last.is_empty() {
        return Some("SELECT ...");
    }
    if last.starts_with("select") {
        if !last.contains(" from ") {
            return Some("FROM <table>");
        }
        if !last.contains(" where ") {
            return Some("WHERE <condition> (optional)");
        }
    } else if last.starts_with("insert") {
        if !last.contains(" values ") {
            return Some("VALUES (...)");
        }
    } else if last.starts_with("update") {
        if !last.contains(" set ") {
            return Some("SET column = value");
        }
        if !last.contains(" where ") {
            return Some("WHERE <condition>");
        }
    } else if last.starts_with("delete") {
        if !last.contains(" from ") {
            return Some("FROM <table>");
        }
        if !last.contains(" where ") {
            return Some("WHERE <condition>");
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::hint;

    #[test]
    fn suggests_next_clause() {
        assert_eq!(hint(""), Some("SELECT ..."));
        assert_eq!(hint("select id "), Some("FROM <table>"));
        assert_eq!(
            hint("select id from users "),
            Some("WHERE <condition> (optional)")
        );
        assert_eq!(hint("select id from users where id = 1 "), None);
        assert_eq!(hint("delete "), Some("FROM <table>"));
        assert_eq!(hint("delete from users "), Some("WHERE <condition>"));
        assert_eq!(hint("select id"), None);
    }
}
