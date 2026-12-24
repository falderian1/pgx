//! Parser for psql-style backslash lines: one command per line, whitespace
//! separated arguments, single-quoted arguments, `#` line comments.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A parsed `\`-command.
    Meta(MetaCommand),
    /// SQL text: all non-meta lines joined, run as one batch.
    Sql(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaCommand {
    /// Command name without the backslash, e.g. `dt` or `set`.
    pub name: String,
    /// Remaining arguments, comments stripped.
    pub args: Vec<String>,
}

/// Parse with `:var` interpolation applied to every line, matching psql:
/// variables interpolate in SQL lines as well as meta-command arguments.
pub fn parse_with_vars(text: &str, vars: &std::collections::HashMap<String, String>) -> Vec<Line> {
    let mut interpolated = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            interpolated.push('\n');
        }
        interpolated.push_str(&interpolate_line(line, vars));
    }
    parse(&interpolated)
}

/// Replace `:name` outside SQL string literals, quoted identifiers, dollar
/// quotes and comments with the variable value. Unknown variables stay as-is.
pub fn interpolate_line(line: &str, vars: &std::collections::HashMap<String, String>) -> String {
    enum Quote {
        None,
        Single { escaped: bool },
        Double,
        Dollar(String),
    }

    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut state = Quote::None;
    let mut i = 0;
    while i < chars.len() {
        match &state {
            Quote::None => match chars[i] {
                '\'' => {
                    let escaped = i > 0
                        && matches!(chars[i - 1], 'E' | 'e')
                        && (i < 2 || !is_word_char(chars[i - 2]));
                    state = Quote::Single { escaped };
                    out.push('\'');
                    i += 1;
                }
                '"' => {
                    state = Quote::Double;
                    out.push('"');
                    i += 1;
                }
                '$' => {
                    if let Some(tag) = dollar_tag(&chars, i) {
                        out.push_str(&tag);
                        i += tag.chars().count();
                        state = Quote::Dollar(tag);
                    } else {
                        out.push('$');
                        i += 1;
                    }
                }
                ':' => {
                    let mut end = i + 1;
                    while end < chars.len()
                        && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
                    {
                        end += 1;
                    }
                    if end == i + 1 {
                        out.push(':');
                    } else {
                        let name: String = chars[i + 1..end].iter().collect();
                        if let Some(value) = vars.get(&name) {
                            out.push_str(value);
                        } else {
                            out.push(':');
                            out.push_str(&name);
                        }
                    }
                    i = end;
                }
                ch => {
                    out.push(ch);
                    i += 1;
                }
            },
            Quote::Single { escaped } => {
                let ch = chars[i];
                out.push(ch);
                if *escaped && ch == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if ch == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    state = Quote::None;
                }
                i += 1;
            }
            Quote::Double => {
                let ch = chars[i];
                out.push(ch);
                if ch == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        out.push('"');
                        i += 2;
                        continue;
                    }
                    state = Quote::None;
                }
                i += 1;
            }
            Quote::Dollar(tag) => {
                if chars[i] == '$' {
                    let tag_chars: Vec<char> = tag.chars().collect();
                    if chars.get(i..i + tag_chars.len()) == Some(tag_chars.as_slice()) {
                        out.extend(tag_chars);
                        i += tag.len();
                        state = Quote::None;
                        continue;
                    }
                }
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn dollar_tag(chars: &[char], start: usize) -> Option<String> {
    let mut j = start + 1;
    if j < chars.len() && chars[j] == '$' {
        return Some("$$".into());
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
    (chars.get(j) == Some(&'$')).then(|| chars[start..=j].iter().collect())
}

/// Parse buffer text into meta commands plus SQL runs.
///
/// A line is a meta command when, after skipping whitespace, its first
/// character is `\`. Consecutive SQL lines run as one batch. A bare `\`
/// flushes any pending SQL and is skipped, matching psql's line-by-line
/// behavior.
pub fn parse(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut sql = String::new();

    for raw in text.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with('\\') {
            flush_sql(&mut lines, &mut sql);
            if let Some(command) = parse_line(trimmed) {
                lines.push(Line::Meta(command));
            }
        } else {
            if !sql.is_empty() {
                sql.push('\n');
            }
            sql.push_str(raw);
        }
    }

    flush_sql(&mut lines, &mut sql);
    lines
}

fn flush_sql(lines: &mut Vec<Line>, sql: &mut String) {
    if sql.trim().is_empty() {
        sql.clear();
        return;
    }
    lines.push(Line::Sql(std::mem::take(sql)));
}

/// One `\` line: name plus space-separated arguments with quoting and
/// `#` comments. Empty comments return `None`.
fn parse_line(line: &str) -> Option<MetaCommand> {
    let body = &line[1..];
    let mut chars = body.chars().peekable();
    let mut name = String::new();
    while let Some(ch) = chars.peek() {
        if ch.is_whitespace() {
            break;
        }
        name.push(*ch);
        chars.next();
    }
    let name = name.to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }

    let rest: String = chars.collect();
    let args = strip_comment(&rest);
    let args = if name == "copy" {
        let trimmed = args.trim();
        if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![trimmed.to_owned()]
        }
    } else {
        split_args(&args)
    };
    Some(MetaCommand { name, args })
}

/// Drop everything from the first `#` outside single quotes.
fn strip_comment(rest: &str) -> String {
    let mut out = String::new();
    let mut in_quote = false;
    for ch in rest.chars() {
        match ch {
            '\'' => {
                in_quote = !in_quote;
                out.push(ch);
            }
            '#' if !in_quote => break,
            _ => out.push(ch),
        }
    }
    out
}

/// Split arguments on whitespace; `'...'` keeps inner spaces, `''` is a quote.
fn split_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    let mut has_content = false;
    for ch in text.chars() {
        match ch {
            '\'' => {
                in_quote = !in_quote;
                has_content = true;
            }
            ch if ch.is_whitespace() && !in_quote => {
                if has_content {
                    args.push(std::mem::take(&mut current));
                    has_content = false;
                }
            }
            ch if in_quote => current.push(ch),
            _ => {
                current.push(ch);
                has_content = true;
            }
        }
    }
    if has_content {
        args.push(current);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::{Line, MetaCommand, parse};

    fn meta(name: &str, args: &[&str]) -> Line {
        Line::Meta(MetaCommand {
            name: name.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        })
    }

    #[test]
    fn parses_basic_command() {
        assert_eq!(
            parse("\\dt").first(),
            Some(&Line::Meta(MetaCommand {
                name: "dt".into(),
                args: vec![]
            }))
        );
    }

    #[test]
    fn parses_quoted_argument_with_spaces() {
        let text = r"\select 'my table' where x = 1";
        assert_eq!(
            parse(text).first(),
            Some(&meta("select", &["my table", "where", "x", "=", "1"]))
        );
    }

    #[test]
    fn strips_comments_outside_quotes() {
        assert_eq!(
            parse("\\dt # listing tables").first(),
            Some(&meta("dt", &[]))
        );
        assert_eq!(
            parse(r"\echo 'a # b'").first(),
            Some(&meta("echo", &["a # b"]))
        );
    }

    #[test]
    fn comment_only_line_is_skipped_but_named_command_kept() {
        // A bare `#` line is SQL text (psql behavior), not a meta comment.
        assert!(parse("").is_empty());
        assert_eq!(
            parse("\\dt #").first(),
            Some(&meta("dt", &[])),
            "a comment after a command does not cancel it"
        );
    }

    #[test]
    fn keeps_no_arg_commands_and_d_plus() {
        assert_eq!(parse("\\l").first(), Some(&meta("l", &[])));
        assert_eq!(parse("\\d+").first(), Some(&meta("d+", &[])));
        assert_eq!(parse("\\d+ users").first(), Some(&meta("d+", &["users"])));
    }

    #[test]
    fn command_is_case_insensitive() {
        assert_eq!(parse("\\DT").first(), Some(&meta("dt", &[])));
    }

    #[test]
    fn splits_sql_runs_and_meta() {
        let lines = parse("select 1;\nselect 2;\n\\dt\n\\echo hi");
        assert_eq!(lines.len(), 3);
        match &lines[0] {
            Line::Sql(sql) => {
                assert!(sql.contains("select 1;"));
                assert!(sql.contains("select 2;"));
            }
            other => panic!("expected sql, got {other:?}"),
        }
        assert_eq!(lines[1], meta("dt", &[]));
        assert_eq!(lines[2], meta("echo", &["hi"]));
    }

    #[test]
    fn keeps_sql_after_meta_commands() {
        let lines = parse("\\dt\nselect 1;\n\\dv\nselect 2;");
        assert_eq!(
            lines,
            vec![
                meta("dt", &[]),
                Line::Sql("select 1;".into()),
                meta("dv", &[]),
                Line::Sql("select 2;".into()),
            ]
        );
    }

    #[test]
    fn keeps_multiline_sql_between_meta_commands() {
        let lines = parse("\\set x 1\nselect 1,\n       2;\n\\echo done");
        assert_eq!(
            lines,
            vec![
                meta("set", &["x", "1"]),
                Line::Sql("select 1,\n       2;".into()),
                meta("echo", &["done"]),
            ]
        );
    }

    #[test]
    fn copy_keeps_raw_clause_for_option_parsing() {
        let lines = parse("\\copy users to 'x.csv' with (format csv, delimiter ',')");
        assert_eq!(
            lines,
            vec![Line::Meta(super::MetaCommand {
                name: "copy".into(),
                args: vec!["users to 'x.csv' with (format csv, delimiter ',')".into()],
            })]
        );
    }

    #[test]
    fn interpolates_vars_before_parsing() {
        let mut vars = std::collections::HashMap::new();
        vars.insert("rel".to_owned(), "users".to_owned());
        vars.insert("rest".to_owned(), "quoted arg".to_owned());
        let lines = super::parse_with_vars("\\dt :rel # c", &vars);
        assert_eq!(lines.first(), Some(&meta("dt", &["users"])));
        let lines = super::parse_with_vars("\\echo :rest", &vars);
        assert_eq!(lines.first(), Some(&meta("echo", &["quoted", "arg"])));
    }

    #[test]
    fn unknown_variables_are_left_alone() {
        let vars = std::collections::HashMap::new();
        let lines = super::parse_with_vars("\\echo :missing", &vars);
        assert_eq!(lines.first(), Some(&meta("echo", &[":missing"])));
    }

    #[test]
    fn interpolates_in_sql_lines_too() {
        let mut vars = std::collections::HashMap::new();
        vars.insert("rel".to_owned(), "users".to_owned());
        let lines = super::parse_with_vars("select * from :rel where x = 'a:b';", &vars);
        match lines.first() {
            Some(Line::Sql(sql)) => assert_eq!(sql, "select * from users where x = 'a:b';"),
            other => panic!("expected sql, got {other:?}"),
        }
    }

    #[test]
    fn interpolation_skips_quoted_identifiers_dollar_and_escape_strings() {
        let mut vars = std::collections::HashMap::new();
        vars.insert("var".to_owned(), "VALUE".to_owned());
        let sql =
            super::interpolate_line(r#"select "col:var", $$:var$$, E'it\'s :var', :var;"#, &vars);
        assert_eq!(sql, r#"select "col:var", $$:var$$, E'it\'s :var', VALUE;"#);
        let sql = super::interpolate_line("select $$a :var b$$, :var", &vars);
        assert_eq!(sql, "select $$a :var b$$, VALUE");
        assert_eq!(
            super::interpolate_line("it's '' :var", &vars),
            "it's '' :var"
        );
    }
}
