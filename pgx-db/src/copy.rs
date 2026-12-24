//! Streaming export: `COPY (query) TO STDOUT` written straight to disk in
//! constant memory, plus client-side `\copy` (CSV in) for tier 2.
//!
//! The streaming path never materialises rows: `copy_out` yields chunks
//! that go to the file writer immediately.

use crate::{error::DbError, exec::DbConnection};
use futures_util::SinkExt;
use std::{
    fs::File,
    io::{BufWriter, Read, Write},
    path::Path,
};
use tokio_postgres::{CopyInSink, CopyOutStream};

/// Stream `COPY (query) TO STDOUT` in CSV or TSV with a header row.
pub async fn copy_query_to_file(
    connection: &DbConnection,
    query: &str,
    path: &Path,
    format: crate::export::Format,
) -> Result<u64, DbError> {
    let options = match format {
        crate::export::Format::Tsv => "FORMAT csv, HEADER true, DELIMITER E'\\t'",
        _ => "FORMAT csv, HEADER true",
    };
    let wrapped = wrap_copy_query(query, options);
    copy_out_to_file(connection, &wrapped, path).await
}

/// Stream raw `COPY ... TO STDOUT` text into `path`.
pub async fn copy_out_to_file(
    connection: &DbConnection,
    copy_sql: &str,
    path: &Path,
) -> Result<u64, DbError> {
    let mut stream = std::pin::pin!(
        connection
            .copy_out_stream(copy_sql)
            .await
            .map_err(|error| DbError::msg(error.to_string()))?
    );
    let file = File::create(path)
        .map_err(|error| DbError::msg(format!("cannot create {}: {error}", path.display())))?;
    let mut writer = BufWriter::new(file);
    let mut chunks = 0u64;
    use futures_util::StreamExt;
    while let Some(result) = stream.as_mut().next().await {
        let chunk = result.map_err(|error| DbError::msg(error.to_string()))?;
        writer
            .write_all(&chunk)
            .map_err(|error| DbError::msg(format!("write failed: {error}")))?;
        chunks += 1;
    }
    writer
        .flush()
        .map_err(|error| DbError::msg(format!("flush failed: {error}")))?;
    Ok(chunks)
}

/// Stream `COPY table FROM STDIN WITH (FORMAT csv)` from `path`.
///
/// Client-side `\copy`: the file is fed in chunks; the server streams it.
pub async fn copy_csv_from_file(
    connection: &DbConnection,
    table: &str,
    path: &Path,
) -> Result<u64, DbError> {
    copy_from_file(connection, table, path, crate::export::Format::Csv, &[]).await
}

/// Client-side `\copy` import for CSV/TSV files with optional column mapping.
pub async fn copy_from_file(
    connection: &DbConnection,
    table: &str,
    path: &Path,
    format: crate::export::Format,
    columns: &[String],
) -> Result<u64, DbError> {
    let delimiter = match format {
        crate::export::Format::Tsv => "E'\\t'",
        _ => "','",
    };
    let column_list = if columns.is_empty() {
        String::new()
    } else {
        format!(" ({})", columns.join(", "))
    };
    let copy_sql = if column_list.is_empty() {
        format!("COPY {table} FROM STDIN WITH (FORMAT csv, HEADER true, DELIMITER {delimiter})")
    } else {
        format!(
            "COPY {table}{column_list} FROM STDIN WITH (FORMAT csv, HEADER true, DELIMITER {delimiter})"
        )
    };
    copy_in_stream(connection, &copy_sql, path).await
}

async fn copy_in_stream(
    connection: &DbConnection,
    copy_sql: &str,
    path: &Path,
) -> Result<u64, DbError> {
    let file = File::open(path)
        .map_err(|error| DbError::msg(format!("cannot read {}: {error}", path.display())))?;
    let mut reader = std::io::BufReader::new(file);
    let mut sink = std::pin::pin!(
        connection
            .copy_in_sink(copy_sql)
            .await
            .map_err(|error| DbError::msg(error.to_string()))?
    );
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buf)
            .map_err(|error| DbError::msg(format!("read failed: {error}")))?;
        if read == 0 {
            break;
        }
        sink.as_mut()
            .send(bytes::Bytes::copy_from_slice(&buf[..read]))
            .await
            .map_err(|error| DbError::msg(error.to_string()))?;
        total += read as u64;
    }
    sink.as_mut()
        .finish()
        .await
        .map_err(|error| DbError::msg(error.to_string()))?;
    Ok(total)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyDirection {
    From,
    To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyFormat {
    Csv,
    Text,
    Binary,
}

impl CopyFormat {
    fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "csv" => Ok(Self::Csv),
            "text" => Ok(Self::Text),
            "binary" => Ok(Self::Binary),
            other => Err(format!("unsupported COPY format: {other}")),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Text => "text",
            Self::Binary => "binary",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyOptions {
    pub format: Option<CopyFormat>,
    pub delimiter: Option<String>,
    pub header: Option<bool>,
    pub null: Option<String>,
    pub quote: Option<String>,
    pub escape: Option<String>,
    pub force_quote: Option<String>,
    pub force_not_null: Option<String>,
    pub force_null: Option<String>,
    pub encoding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyCommand {
    pub table: String,
    pub columns: Vec<String>,
    pub direction: CopyDirection,
    pub path: String,
    pub options: CopyOptions,
}

impl CopyCommand {
    pub fn copy_sql(&self) -> String {
        let columns = if self.columns.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.columns.join(", "))
        };
        let target = match self.direction {
            CopyDirection::From => "FROM STDIN",
            CopyDirection::To => "TO STDOUT",
        };
        format!(
            "COPY {}{} {} WITH ({})",
            self.table,
            columns,
            target,
            self.options.sql_clause()
        )
    }
}

impl CopyOptions {
    /// Render the option list, keeping the app's CSV+HEADER default when no
    /// format was requested.
    pub fn sql_clause(&self) -> String {
        let format = self.format.unwrap_or(CopyFormat::Csv);
        let mut parts = vec![format!("FORMAT {}", format.as_str())];
        let header = self.header.unwrap_or(matches!(format, CopyFormat::Csv));
        if header {
            parts.push("HEADER true".into());
        } else if self.header == Some(false) {
            parts.push("HEADER false".into());
        }
        if let Some(value) = &self.delimiter {
            parts.push(format!("DELIMITER {}", sql_literal(value)));
        }
        if let Some(value) = &self.null {
            parts.push(format!("NULL {}", sql_literal(value)));
        }
        if let Some(value) = &self.quote {
            parts.push(format!("QUOTE {}", sql_literal(value)));
        }
        if let Some(value) = &self.escape {
            parts.push(format!("ESCAPE {}", sql_literal(value)));
        }
        if let Some(value) = &self.force_quote {
            parts.push(format!("FORCE_QUOTE {}", force_list(value)));
        }
        if let Some(value) = &self.force_not_null {
            parts.push(format!("FORCE_NOT_NULL {}", force_list(value)));
        }
        if let Some(value) = &self.force_null {
            parts.push(format!("FORCE_NULL {}", force_list(value)));
        }
        if let Some(value) = &self.encoding {
            parts.push(format!("ENCODING {}", sql_literal(value)));
        }
        parts.join(", ")
    }

    fn apply(&mut self, name: &str, value: Option<String>) -> Result<(), String> {
        let need = |value: Option<String>| -> Result<String, String> {
            value.ok_or_else(|| format!("COPY option {name} requires a value"))
        };
        match name {
            "format" => {
                self.format = Some(CopyFormat::parse(&need(value)?)?);
            }
            "header" => {
                let raw = value.unwrap_or_else(|| "true".into());
                self.header = Some(parse_bool(&raw)?);
            }
            "delimiter" => {
                let value = need(value)?;
                validate_single_char("delimiter", &value)?;
                self.delimiter = Some(value);
            }
            "null" => {
                self.null = Some(need(value)?);
            }
            "quote" => {
                let value = need(value)?;
                validate_single_char("quote", &value)?;
                self.quote = Some(value);
            }
            "escape" => {
                let value = need(value)?;
                validate_single_char("escape", &value)?;
                self.escape = Some(value);
            }
            "force_quote" => {
                let value = need(value)?;
                if value.is_empty() {
                    return Err("COPY option force_quote requires columns".into());
                }
                self.force_quote = Some(value);
            }
            "force_not_null" => {
                let value = need(value)?;
                if value.is_empty() {
                    return Err("COPY option force_not_null requires columns".into());
                }
                self.force_not_null = Some(value);
            }
            "force_null" => {
                let value = need(value)?;
                if value.is_empty() {
                    return Err("COPY option force_null requires columns".into());
                }
                self.force_null = Some(value);
            }
            "encoding" => {
                let value = need(value)?;
                if value.is_empty() {
                    return Err("COPY option encoding requires a value".into());
                }
                self.encoding = Some(value);
            }
            other => return Err(format!("unsupported COPY option: {other}")),
        }
        Ok(())
    }
}

fn force_list(value: &str) -> String {
    if value == "*" || (value.starts_with('(') && value.ends_with(')')) {
        value.to_owned()
    } else {
        format!("({value})")
    }
}

fn sql_literal(value: &str) -> String {
    let needs_escape = value
        .chars()
        .any(|ch| ch.is_control() || ch == '\\' || ch == '\'');
    if needs_escape && value.chars().any(|ch| ch.is_control() || ch == '\\') {
        let mut out = String::from("E'");
        for ch in value.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                other => out.push(other),
            }
        }
        out.push('\'');
        out
    } else {
        format!("'{}'", value.replace('\'', "''"))
    }
}

fn validate_single_char(name: &str, value: &str) -> Result<(), String> {
    if value.chars().count() != 1 {
        return Err(format!("COPY {name} must be a single character"));
    }
    Ok(())
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "on" | "1" | "yes" => Ok(true),
        "false" | "off" | "0" | "no" => Ok(false),
        other => Err(format!("invalid COPY boolean: {other}")),
    }
}

/// Parse `\copy table [(columns)] from|to 'file' [with (options)]`.
/// `args` may be the raw clause as one string or legacy whitespace tokens.
pub fn parse_copy_command(args: &[String]) -> Result<CopyCommand, String> {
    let raw = args.join(" ");
    let mut parser = CopyParser {
        chars: raw.chars().collect(),
        pos: 0,
    };
    let table = parser.read_word_until(&[' ', '\t', '\r', '\n', '('])?;
    if table.is_empty() {
        return Err("\\copy expects: \\copy table from|to 'file' [with (...)]".into());
    }
    let mut columns = Vec::new();
    parser.skip_whitespace();
    if parser.peek() == Some('(') {
        parser.bump();
        loop {
            parser.skip_whitespace();
            if parser.peek() == Some(')') {
                parser.bump();
                break;
            }
            let column = parser.read_word_until(&[' ', '\t', '\r', '\n', ',', ')'])?;
            if column.is_empty() {
                return Err("empty column name in \\copy column list".into());
            }
            columns.push(column);
            parser.skip_whitespace();
            match parser.peek() {
                Some(',') => {
                    parser.bump();
                }
                Some(')') => {
                    parser.bump();
                    break;
                }
                _ => return Err("expected ',' or ')' in \\copy column list".into()),
            }
        }
    }
    let direction_word = parser.read_word_until(&[' ', '\t', '\r', '\n', '('])?;
    let direction = match direction_word.to_ascii_lowercase().as_str() {
        "from" => CopyDirection::From,
        "to" => CopyDirection::To,
        _ => return Err("\\copy direction must be from or to".into()),
    };
    parser.skip_whitespace();
    let path = parser.read_path()?;
    if path.is_empty() {
        return Err("\\copy requires a file path".into());
    }
    parser.skip_whitespace();
    let mut options = CopyOptions::default();
    if !parser.at_end() {
        let save = parser.pos;
        let first = parser.read_word_until(&[' ', '\t', '\r', '\n', '(']);
        let is_with = first.is_ok_and(|word| word.eq_ignore_ascii_case("with"));
        if !is_with {
            parser.pos = save;
        }
        parser.skip_whitespace();
        if parser.peek() == Some('(') {
            parser.parse_parenthesized_options(&mut options)?;
        } else {
            parser.parse_legacy_options(&mut options)?;
        }
        parser.skip_whitespace();
        if !parser.at_end() {
            return Err("unexpected trailing text after \\copy options".into());
        }
    }
    Ok(CopyCommand {
        table,
        columns,
        direction,
        path,
        options,
    })
}

struct CopyParser {
    chars: Vec<char>,
    pos: usize,
}

impl CopyParser {
    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn read_word_until(&mut self, stops: &[char]) -> Result<String, String> {
        self.skip_whitespace();
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if ch == '"' {
                out.push(ch);
                self.bump();
                loop {
                    let next = self
                        .bump()
                        .ok_or_else(|| "unterminated quoted identifier in \\copy".to_owned())?;
                    out.push(next);
                    if next == '"' {
                        if self.peek() == Some('"') {
                            out.push('"');
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                continue;
            }
            if stops.contains(&ch) {
                break;
            }
            out.push(ch);
            self.bump();
        }
        Ok(out)
    }

    fn read_path(&mut self) -> Result<String, String> {
        self.skip_whitespace();
        match self.peek() {
            Some('\'') => self.parse_quoted_string(false),
            Some('E' | 'e') if self.peek_at(1) == Some('\'') => {
                self.bump();
                self.parse_quoted_string(true)
            }
            _ => self.read_word_until(&[' ', '\t', '\r', '\n']),
        }
    }

    fn parse_quoted_string(&mut self, escaped: bool) -> Result<String, String> {
        if self.bump() != Some('\'') {
            return Err("expected quoted string".into());
        }
        let mut out = String::new();
        loop {
            let ch = self
                .bump()
                .ok_or_else(|| "unterminated quoted string in \\copy".to_owned())?;
            if ch == '\'' {
                if self.peek() == Some('\'') {
                    self.bump();
                    out.push('\'');
                    continue;
                }
                break;
            }
            if escaped && ch == '\\' {
                let next = self
                    .bump()
                    .ok_or_else(|| "unterminated escape in \\copy".to_owned())?;
                match next {
                    't' => out.push('\t'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000c}'),
                    '\\' => out.push('\\'),
                    '\'' => out.push('\''),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push(ch);
            }
        }
        Ok(out)
    }

    fn read_option_name(&mut self) -> Result<String, String> {
        self.skip_whitespace();
        let word = self.read_word_until(&[' ', '\t', '\r', '\n', ',', '(', ')'])?;
        if word.is_empty() {
            return Err("expected COPY option name".into());
        }
        Ok(word.to_ascii_lowercase())
    }

    fn parse_option_value(&mut self) -> Result<String, String> {
        self.skip_whitespace();
        match self.peek() {
            Some('\'') => self.parse_quoted_string(false),
            Some('E' | 'e') if self.peek_at(1) == Some('\'') => {
                self.bump();
                self.parse_quoted_string(true)
            }
            Some('(') => self.parse_parenthesized_value(),
            Some('*') => {
                self.bump();
                Ok("*".into())
            }
            Some(_) => self.read_word_until(&[' ', '\t', '\r', '\n', ',', ')']),
            None => Err("missing COPY option value".into()),
        }
    }

    fn parse_parenthesized_value(&mut self) -> Result<String, String> {
        if self.bump() != Some('(') {
            return Err("expected '('".into());
        }
        let mut items = Vec::new();
        loop {
            self.skip_whitespace();
            if self.peek() == Some(')') {
                self.bump();
                break;
            }
            let item = self.read_word_until(&[' ', '\t', '\r', '\n', ',', ')'])?;
            if item.is_empty() {
                return Err("empty item in COPY option list".into());
            }
            items.push(item);
            self.skip_whitespace();
            match self.peek() {
                Some(',') => {
                    self.bump();
                }
                Some(')') => {
                    self.bump();
                    break;
                }
                _ => return Err("expected ',' or ')' in COPY option list".into()),
            }
        }
        if items.is_empty() {
            return Err("empty COPY option list".into());
        }
        Ok(format!("({})", items.join(", ")))
    }

    fn parse_parenthesized_options(&mut self, options: &mut CopyOptions) -> Result<(), String> {
        if self.bump() != Some('(') {
            return Err("expected '(' after WITH".into());
        }
        loop {
            self.skip_whitespace();
            if self.peek() == Some(')') {
                self.bump();
                break;
            }
            let name = self.read_option_name()?;
            self.skip_whitespace();
            let value = match self.peek() {
                None => return Err("unterminated COPY option list".into()),
                Some(',') | Some(')') => None,
                Some(_) => Some(self.parse_option_value()?),
            };
            options.apply(&name, value)?;
            self.skip_whitespace();
            match self.peek() {
                Some(',') => {
                    self.bump();
                }
                Some(')') => {
                    self.bump();
                    break;
                }
                _ => return Err("expected ',' or ')' after COPY option".into()),
            }
        }
        Ok(())
    }

    fn parse_legacy_options(&mut self, options: &mut CopyOptions) -> Result<(), String> {
        loop {
            self.skip_whitespace();
            if self.at_end() {
                break;
            }
            if self.peek() == Some(',') {
                self.bump();
                continue;
            }
            let name = self
                .read_word_until(&[' ', '\t', '\r', '\n', ',', '(', ')'])?
                .to_ascii_lowercase();
            if name.is_empty() {
                return Err("expected COPY option".into());
            }
            match name.as_str() {
                "csv" | "text" | "binary" => {
                    options.apply("format", Some(name))?;
                }
                "header" => {
                    self.skip_whitespace();
                    let save = self.pos;
                    let next = self.read_word_until(&[' ', '\t', '\r', '\n', ',', '(', ')'])?;
                    let value = if next.is_empty() {
                        self.pos = save;
                        Some("true".into())
                    } else if parse_bool(&next).is_ok() {
                        Some(next)
                    } else {
                        self.pos = save;
                        Some("true".into())
                    };
                    options.apply("header", value)?;
                }
                _ => {
                    let value = self.parse_option_value()?;
                    options.apply(&name, Some(value))?;
                }
            }
        }
        Ok(())
    }
}

pub async fn run_copy_command(
    connection: &DbConnection,
    command: &CopyCommand,
) -> Result<u64, DbError> {
    let sql = command.copy_sql();
    match command.direction {
        CopyDirection::From => copy_in_stream(connection, &sql, Path::new(&command.path)).await,
        CopyDirection::To => copy_out_to_file(connection, &sql, Path::new(&command.path)).await,
    }
}

impl DbConnection {
    /// Expose `copy_out` for the streaming helpers.
    pub async fn copy_out_stream(&self, sql: &str) -> Result<CopyOutStream, tokio_postgres::Error> {
        self.client.copy_out(sql).await
    }

    /// Expose `copy_in` for the streaming helpers.
    pub async fn copy_in_sink(
        &self,
        sql: &str,
    ) -> Result<CopyInSink<bytes::Bytes>, tokio_postgres::Error> {
        let sink = self.client.copy_in(sql).await?;
        Ok(sink)
    }
}

fn wrap_copy_query(query: &str, options: &str) -> String {
    let query = crate::splitter::split(query)
        .into_iter()
        .next()
        .map(|statement| statement.sql)
        .unwrap_or_else(|| query.to_owned());
    let query = query.trim().trim_end_matches(';').trim_end();
    format!("COPY ({query}) TO STDOUT WITH ({options})")
}

#[cfg(test)]
mod tests {
    use super::{CopyDirection, CopyFormat, parse_copy_command, wrap_copy_query};

    fn parse(text: &str) -> Result<super::CopyCommand, String> {
        parse_copy_command(&[text.to_owned()])
    }

    #[test]
    fn copy_parse_defaults_preserve_csv_header_behavior() {
        let command = parse("users from 'in.csv'").expect("parse");
        assert_eq!(command.table, "users");
        assert!(command.columns.is_empty());
        assert_eq!(command.direction, CopyDirection::From);
        assert_eq!(command.path, "in.csv");
        assert_eq!(
            command.copy_sql(),
            "COPY users FROM STDIN WITH (FORMAT csv, HEADER true)"
        );
    }

    #[test]
    fn copy_parse_columns_options_and_export_sql() {
        let command = parse(
            r#"public.users (id, "Full Name") to '/tmp/out.tsv' with (format csv, delimiter E'\t', header false, null 'NULL', quote '"', escape '"', force_quote *, force_not_null (a, b), force_null c, encoding 'UTF8')"#,
        )
        .expect("parse");
        assert_eq!(command.table, "public.users");
        assert_eq!(
            command.columns,
            vec!["id".to_owned(), "\"Full Name\"".to_owned()]
        );
        assert_eq!(command.direction, CopyDirection::To);
        assert_eq!(command.path, "/tmp/out.tsv");
        assert_eq!(
            command.copy_sql(),
            "COPY public.users (id, \"Full Name\") TO STDOUT WITH (FORMAT csv, HEADER false, DELIMITER E'\\t', NULL 'NULL', QUOTE '\"', ESCAPE '\"', FORCE_QUOTE *, FORCE_NOT_NULL (a, b), FORCE_NULL (c), ENCODING 'UTF8')"
        );
    }

    #[test]
    fn copy_parse_legacy_with_options_and_quoted_path() {
        let command =
            parse("users from 'it''s.csv' with csv header delimiter ';' null ''").expect("parse");
        assert_eq!(command.path, "it's.csv");
        assert_eq!(command.options.format, Some(CopyFormat::Csv));
        assert_eq!(command.options.header, Some(true));
        assert_eq!(command.options.delimiter.as_deref(), Some(";"));
        assert_eq!(command.options.null.as_deref(), Some(""));
        assert_eq!(
            command.copy_sql(),
            "COPY users FROM STDIN WITH (FORMAT csv, HEADER true, DELIMITER ';', NULL '')"
        );
    }

    #[test]
    fn copy_parse_legacy_token_arguments_still_work() {
        let args = vec!["users".to_owned(), "to".to_owned(), "out.csv".to_owned()];
        let command = parse_copy_command(&args).expect("parse");
        assert_eq!(command.direction, CopyDirection::To);
        assert_eq!(command.path, "out.csv");
        assert_eq!(
            command.copy_sql(),
            "COPY users TO STDOUT WITH (FORMAT csv, HEADER true)"
        );
    }

    #[test]
    fn copy_parse_format_text_does_not_force_csv_header() {
        let command =
            parse("users to 'out.txt' with (format text, delimiter E'\t')").expect("parse");
        assert_eq!(
            command.copy_sql(),
            "COPY users TO STDOUT WITH (FORMAT text, DELIMITER E'\\t')"
        );
    }

    #[test]
    fn copy_parse_rejects_bad_values() {
        assert!(parse("users sideways 'x.csv'").is_err());
        assert!(parse("users from").is_err());
        assert!(parse("users from 'x' with (format json)").is_err());
        assert!(parse("users from 'x' with (delimiter 'ab')").is_err());
        assert!(parse("users from 'x' with (unknown true)").is_err());
        assert!(parse("users from 'x' with (format csv").is_err());
        assert!(parse("users from 'x' with (header maybe)").is_err());
    }

    #[test]
    fn copy_wrap_strips_trailing_semicolon_and_comments() {
        let query = wrap_copy_query("select 1; -- trailing note", "FORMAT csv");
        assert_eq!(query, "COPY (select 1) TO STDOUT WITH (FORMAT csv)");
        let query = wrap_copy_query("select ';' as semi;", "FORMAT csv");
        assert_eq!(
            query,
            "COPY (select ';' as semi) TO STDOUT WITH (FORMAT csv)"
        );
    }

    // Streaming paths need a live database; the live test file covers them.
}
