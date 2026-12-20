#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub sql: String,
    /// Character offset of the first non-whitespace character in the buffer.
    pub start: usize,
}

/// Split SQL on semicolons while respecting quotes, dollar quotes and comments.
pub fn split(sql: &str) -> Vec<Statement> {
    let chars: Vec<char> = sql.chars().collect();
    let mut statements = Vec::new();
    let mut i = 0;
    let mut start;

    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        start = i;
        let mut has_code = false;

        while i < chars.len() {
            match chars[i] {
                '\'' => {
                    has_code = true;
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
                    has_code = true;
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
                    i += 2;
                    while i < chars.len() && chars[i] != '\n' {
                        i += 1;
                    }
                }
                '/' if chars.get(i + 1) == Some(&'*') => {
                    i = skip_block_comment(&chars, i + 2);
                }
                '$' => {
                    has_code = true;
                    let inside_identifier = i > 0 && is_word_char(chars[i - 1]);
                    if !inside_identifier && let Some(body_start) = dollar_tag_end(&chars, i) {
                        i = skip_dollar_quote(&chars, i, body_start);
                    } else {
                        i += 1;
                    }
                }
                ';' => {
                    i += 1;
                    break;
                }
                ch if ch.is_whitespace() => i += 1,
                _ => {
                    has_code = true;
                    i += 1;
                }
            }
        }

        let text: String = chars[start..i].iter().collect();
        if has_code && !text.trim().is_empty() {
            statements.push(Statement { sql: text, start });
        }
    }

    statements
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

fn dollar_tag_end(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    if j < chars.len() && chars[j] == '$' {
        return Some(j + 1);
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
    (chars.get(j) == Some(&'$')).then_some(j + 1)
}

fn skip_dollar_quote(chars: &[char], open_start: usize, body_start: usize) -> usize {
    let tag: String = chars[open_start..body_start].iter().collect();
    let mut j = body_start;
    while j < chars.len() {
        if chars[j] == '$'
            && let Some(tag_end) = dollar_tag_end(chars, j)
        {
            let candidate: String = chars[j..tag_end].iter().collect();
            if candidate == tag {
                return tag_end;
            }
        }
        j += 1;
    }
    chars.len()
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn splits_simple_statements() {
        let statements = split("select 1; select 2;");
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].sql, "select 1;");
        assert_eq!(statements[1].start, 10);
    }

    #[test]
    fn ignores_semicolons_in_strings_and_comments() {
        let sql = "select 'a;b'; -- c;\nselect /* ; */ 2;";
        let statements = split(sql);
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].sql, "select 'a;b';");
    }

    #[test]
    fn handles_nested_block_comments_and_dollar_quotes() {
        let sql = "select /* outer /* inner ; */ done */ $tag$a;b$tag$; select 2;";
        let statements = split(sql);
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[1].sql.trim(), "select 2;");
    }

    #[test]
    fn handles_escaped_quotes() {
        let sql = "select 'it''s; fine'; select E'a\\';b';";
        assert_eq!(split(sql).len(), 2);
    }

    #[test]
    fn skips_comment_only_and_whitespace_segments() {
        assert!(split("-- only a comment\n").is_empty());
        assert!(split("/* only a comment */").is_empty());
        assert!(split(" ; ; \n\t").is_empty());
        let statements = split("select 1; -- trailing comment\n/* trailing */");
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].sql, "select 1;");
    }

    #[test]
    fn preserves_character_offsets_with_unicode_and_crlf() {
        let statements = split("select '日';\r\nselect 2;");
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].start, 0);
        assert_eq!(statements[1].start, 13);
        assert_eq!(statements[1].sql, "select 2;");
    }

    #[test]
    fn handles_quoted_identifiers_and_unterminated_constructs() {
        let statements = split("select \"a;b\" from t; select /* open");
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].sql, "select \"a;b\" from t;");
        assert_eq!(split("select 'unterminated").len(), 1);
        assert_eq!(split("select $$unterminated").len(), 1);
    }

    #[test]
    fn dollar_inside_identifier_does_not_start_dollar_quote() {
        let statements = split("select foo$bar$baz; select 2;");
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].sql, "select foo$bar$baz;");
    }
}
