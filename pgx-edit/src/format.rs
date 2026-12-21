//! Minimal SQL formatter: uppercase keywords, clause line breaks, and
//! consistent spacing. Built on the existing SQL lexer, no parser.

use crate::highlight::{TokenKind, lex};

const CLAUSE_KEYWORDS: &[&str] = &[
    "select",
    "from",
    "where",
    "group",
    "order",
    "having",
    "limit",
    "offset",
    "insert",
    "update",
    "delete",
    "values",
    "set",
    "returning",
    "union",
];

/// Format SQL text. Strings, comments and identifiers are preserved.
pub fn format_sql(sql: &str) -> String {
    let tokens: Vec<_> = lex(sql)
        .into_iter()
        .filter(|token| token.kind != TokenKind::Whitespace)
        .collect();
    let mut out = String::new();
    let mut at_line_start = true;
    for (index, token) in tokens.iter().enumerate() {
        let text = &sql[token.start..token.end];
        let lower = text.to_ascii_lowercase();
        let prev = index.checked_sub(1).map(|i| &tokens[i]);
        let prev_text = prev.map(|p| &sql[p.start..p.end]);
        let prev_kind = prev.map(|p| p.kind);

        if token.kind == TokenKind::Keyword && CLAUSE_KEYWORDS.contains(&lower.as_str()) {
            let starts_clause = lower != "set";
            if starts_clause && !at_line_start {
                out.push('\n');
                at_line_start = true;
            }
        }

        if !at_line_start {
            let no_space_before = matches!(text, "," | ";" | ")" | "." | ":")
                || (text == "(" && prev_kind == Some(TokenKind::Function));
            let no_space_after_prev =
                prev_text.is_some_and(|prev_text| matches!(prev_text, "(" | "." | "::"));
            if !no_space_before && !no_space_after_prev {
                out.push(' ');
            }
        }

        if text == ";" {
            out.push(';');
            out.push('\n');
            at_line_start = true;
            continue;
        }

        if token.kind == TokenKind::Keyword {
            out.push_str(&text.to_ascii_uppercase());
        } else {
            out.push_str(text);
        }
        at_line_start = false;
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        let mut result = trimmed.to_owned();
        result.push('\n');
        result
    }
}

#[cfg(test)]
mod tests {
    use super::format_sql;

    #[test]
    fn formats_simple_select() {
        let out = format_sql("select id, name from users where active = true");
        assert_eq!(out, "SELECT id, name\nFROM users\nWHERE active = true\n");
    }

    #[test]
    fn preserves_strings_comments_and_functions() {
        let out = format_sql("select count(*), 'from where' as x from t -- note\nwhere a=1");
        assert!(out.contains("SELECT count(*)"), "{out}");
        assert!(out.contains("'from where'"), "{out}");
        assert!(out.contains("-- note"), "{out}");
        assert!(out.contains("\nFROM t"), "{out}");
        assert!(out.contains("\nWHERE a = 1"), "{out}");
    }

    #[test]
    fn splits_multiple_statements() {
        let out = format_sql("select 1;   select 2;");
        assert_eq!(out, "SELECT 1;\nSELECT 2;\n");
    }
}
