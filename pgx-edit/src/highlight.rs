#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Whitespace,
    Keyword,
    String,
    Number,
    Comment,
    Function,
    Identifier,
    Punctuation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

const KEYWORDS: &[&str] = &[
    "select",
    "from",
    "where",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "on",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "table",
    "drop",
    "alter",
    "as",
    "and",
    "or",
    "not",
    "null",
    "is",
    "in",
    "distinct",
    "case",
    "when",
    "then",
    "else",
    "end",
    "with",
    "interval",
    "asc",
    "desc",
    "returning",
];

/// Small SQL lexer. Byte offsets are used so callers can slice the source directly.
pub fn lex(source: &str) -> Vec<Token> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let start = i;
        let ch = bytes[i];

        if ch.is_ascii_whitespace() {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            tokens.push(Token {
                start,
                end: i,
                kind: TokenKind::Whitespace,
            });
            continue;
        }

        if ch == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            tokens.push(Token {
                start,
                end: i,
                kind: TokenKind::Comment,
            });
            continue;
        }

        if ch == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            tokens.push(Token {
                start,
                end: i,
                kind: TokenKind::Comment,
            });
            continue;
        }

        if ch == b'\'' || ch == b'"' {
            let quote = ch;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            tokens.push(Token {
                start,
                end: i,
                kind: TokenKind::String,
            });
            continue;
        }

        if ch.is_ascii_digit() || (ch == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            tokens.push(Token {
                start,
                end: i,
                kind: TokenKind::Number,
            });
            continue;
        }

        if ch.is_ascii_alphabetic() || ch == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = source[start..i].to_ascii_lowercase();
            let kind = if KEYWORDS.contains(&word.as_str()) {
                TokenKind::Keyword
            } else if bytes.get(i) == Some(&b'(') {
                TokenKind::Function
            } else {
                TokenKind::Identifier
            };
            tokens.push(Token {
                start,
                end: i,
                kind,
            });
            continue;
        }

        let len = source[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        i += len;
        tokens.push(Token {
            start,
            end: i,
            kind: TokenKind::Punctuation,
        });
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::{TokenKind, lex};

    #[test]
    fn highlights_sql_tokens() {
        let source = "select count(*) from t where x = 'a''b' -- note\n";
        let tokens = lex(source);
        let kinds: Vec<TokenKind> = tokens.iter().map(|token| token.kind).collect();
        assert!(kinds.contains(&TokenKind::Keyword));
        assert!(kinds.contains(&TokenKind::Function));
        assert!(kinds.contains(&TokenKind::String));
        assert!(kinds.contains(&TokenKind::Comment));
    }

    #[test]
    fn token_offsets_slice_source() {
        let source = "select id";
        let tokens = lex(source);
        assert_eq!(&source[tokens[0].start..tokens[0].end], "select");
        assert_eq!(&source[tokens[2].start..tokens[2].end], "id");
    }

    #[test]
    fn unicode_source_tokens_stay_on_char_boundaries() {
        let source = "select 'привет' as ∅, 'a'";
        let tokens = lex(source);
        for token in &tokens {
            assert!(source.is_char_boundary(token.start));
            assert!(source.is_char_boundary(token.end));
            let _ = &source[token.start..token.end];
        }
        let empty = lex("∅");
        assert_eq!(&"∅"[empty[0].start..empty[0].end], "∅");
    }
}
