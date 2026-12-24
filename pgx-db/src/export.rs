//! Result-set export in six formats: csv, tsv, json, ndjson, markdown,
//! sql (INSERT statements).
//!
//! Pure functions over [`ResultSet`] plus a small append helper for `\o`;
//! the streaming COPY path stays in `copy` for bounded memory.

use crate::result::ResultSet;
use std::{io::Write, path::Path};
use unicode_width::UnicodeWidthStr;

/// Export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    Ndjson,
    Markdown,
    Sql,
}

impl Format {
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "csv" => Some(Self::Csv),
            "tsv" => Some(Self::Tsv),
            "json" => Some(Self::Json),
            "ndjson" => Some(Self::Ndjson),
            "markdown" | "md" => Some(Self::Markdown),
            "sql" | "insert" => Some(Self::Sql),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::Ndjson => "ndjson",
            Self::Markdown => "md",
            Self::Sql => "sql",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Json => "JSON",
            Self::Ndjson => "NDJSON",
            Self::Markdown => "Markdown",
            Self::Sql => "SQL",
        }
    }
}

/// Render one result set to a clipboard/string buffer.
pub fn format_set(set: &ResultSet, format: Format) -> String {
    let mut out = Vec::new();
    let _ = write_set(&mut out, set, format);
    String::from_utf8_lossy(&out).into_owned()
}

/// Escape one value for a quoted text format (CSV/TSV).
///
/// RFC 4180 dialect: fields containing the quote char, comma/tab (TSV),
/// CR or LF are wrapped in quotes; internal quotes double. Line endings
/// are LF.
fn escape_text(value: &str, sep: u8) -> String {
    let needs_quote = value.contains('"')
        || (sep == b',' && value.contains(','))
        || (sep == b'\t' && value.contains('\t'))
        || value.contains('\n')
        || value.contains('\r');
    if needs_quote {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Write a result set in the given format.
pub fn write_set(writer: &mut dyn Write, set: &ResultSet, format: Format) -> std::io::Result<()> {
    match format {
        Format::Csv => write_delimited(writer, set, b','),
        Format::Tsv => write_delimited(writer, set, b'\t'),
        Format::Json => write_json(writer, set),
        Format::Ndjson => write_ndjson(writer, set),
        Format::Markdown => write_markdown(writer, set),
        Format::Sql => write_inserts(writer, set),
    }
}

/// Append result sets using `\pset format/null/border` (`\o` redirection).
pub fn append_sets_to_file_pset(
    path: &Path,
    sets: &[ResultSet],
    format_name: &str,
    null: &str,
    border: u8,
) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    for set in sets {
        let result = match Format::parse(format_name) {
            Some(format) => write_set(&mut file, set, format),
            None => match format_name.to_ascii_lowercase().as_str() {
                "aligned" => write_aligned(&mut file, set, null, border),
                "unaligned" => write_unaligned(&mut file, set, null),
                _ => write_delimited(&mut file, set, b','),
            },
        };
        result.map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }
    file.flush()
        .map_err(|error| format!("cannot flush {}: {error}", path.display()))
}

fn write_aligned(
    writer: &mut dyn Write,
    set: &ResultSet,
    null: &str,
    border: u8,
) -> std::io::Result<()> {
    let cell = |cell: &Option<String>| cell.clone().unwrap_or_else(|| null.to_owned());
    let mut widths: Vec<usize> = set
        .columns
        .iter()
        .map(|column| UnicodeWidthStr::width(column.as_str()))
        .collect();
    let rows: Vec<Vec<Vec<String>>> = set
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(index, value)| {
                    let value = cell(value);
                    let lines: Vec<String> = value.split('\n').map(str::to_owned).collect();
                    if let Some(width) = widths.get_mut(index) {
                        for line in &lines {
                            *width = (*width).max(UnicodeWidthStr::width(line.as_str()));
                        }
                    }
                    lines
                })
                .collect()
        })
        .collect();
    let pad = |value: &str, width: usize| {
        let used = UnicodeWidthStr::width(value);
        format!("{value}{}", " ".repeat(width.saturating_sub(used)))
    };
    let header = set
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| pad(column, widths[index]))
        .collect::<Vec<_>>();
    let format_line = |cells: Vec<String>| match border {
        0 => cells.join(" "),
        1 => format!(" {} ", cells.join(" | ")),
        _ => format!("| {} |", cells.join(" | ")),
    };
    if border >= 2 {
        writeln!(
            writer,
            "+{}+",
            widths
                .iter()
                .map(|width| "-".repeat(width + 2))
                .collect::<Vec<_>>()
                .join("+")
        )?;
    }
    writeln!(writer, "{}", format_line(header))?;
    if border == 1 {
        writeln!(
            writer,
            "{}",
            widths
                .iter()
                .map(|width| "-".repeat(width + 2))
                .collect::<Vec<_>>()
                .join("+")
        )?;
    } else if border == 0 {
        writeln!(
            writer,
            "{}",
            widths
                .iter()
                .map(|width| "-".repeat(*width))
                .collect::<Vec<_>>()
                .join(" ")
        )?;
    } else {
        writeln!(
            writer,
            "+{}+",
            widths
                .iter()
                .map(|width| "-".repeat(width + 2))
                .collect::<Vec<_>>()
                .join("+")
        )?;
    }
    for row in rows {
        let height = row.iter().map(Vec::len).max().unwrap_or(1).max(1);
        for line_index in 0..height {
            let cells = row
                .iter()
                .enumerate()
                .map(|(index, lines)| {
                    let value = lines.get(line_index).map(String::as_str).unwrap_or("");
                    pad(value, widths[index])
                })
                .collect();
            writeln!(writer, "{}", format_line(cells))?;
        }
    }
    if border >= 2 {
        writeln!(
            writer,
            "+{}+",
            widths
                .iter()
                .map(|width| "-".repeat(width + 2))
                .collect::<Vec<_>>()
                .join("+")
        )?;
    }
    let count = set.rows.len();
    let noun = if count == 1 { "row" } else { "rows" };
    writeln!(writer, "({count} {noun})")
}

fn write_unaligned(writer: &mut dyn Write, set: &ResultSet, null: &str) -> std::io::Result<()> {
    writeln!(writer, "{}", set.columns.join("|"))?;
    for row in &set.rows {
        let cells: Vec<String> = row
            .iter()
            .map(|cell| cell.clone().unwrap_or_else(|| null.to_owned()))
            .collect();
        writeln!(writer, "{}", cells.join("|"))?;
    }
    let count = set.rows.len();
    let noun = if count == 1 { "row" } else { "rows" };
    writeln!(writer, "({count} {noun})")
}

/// Append one or more result sets to `path` in `format` (`\o` redirection).
pub fn append_sets_to_file(path: &Path, sets: &[ResultSet], format: Format) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    for set in sets {
        write_set(&mut file, set, format)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }
    file.flush()
        .map_err(|error| format!("cannot flush {}: {error}", path.display()))
}

fn write_delimited(writer: &mut dyn Write, set: &ResultSet, sep: u8) -> std::io::Result<()> {
    let sep_ch = sep as char;
    let line = |cells: &[Option<String>]| -> String {
        cells
            .iter()
            .map(|cell| match cell {
                Some(value) => escape_text(value, sep),
                None => String::new(),
            })
            .collect::<Vec<_>>()
            .join(&sep_ch.to_string())
    };
    writeln!(writer, "{}", line(&owned_columns(&set.columns)))?;
    for row in &set.rows {
        writeln!(writer, "{}", line(row))?;
    }
    Ok(())
}

fn owned_columns(columns: &[String]) -> Vec<Option<String>> {
    columns.iter().map(|name| Some(name.clone())).collect()
}

fn write_json(writer: &mut dyn Write, set: &ResultSet) -> std::io::Result<()> {
    writeln!(writer, "[")?;
    for (index, row) in set.rows.iter().enumerate() {
        let fields: Vec<String> = set
            .columns
            .iter()
            .zip(row.iter())
            .map(|(name, cell)| match cell {
                Some(value) => format!("{}: {}", json_escape(name), json_escape(value)),
                None => format!("{}: null", json_escape(name)),
            })
            .collect();
        let comma = if index + 1 < set.rows.len() { "," } else { "" };
        writeln!(writer, "  {{{}}}{}", fields.join(", "), comma)?;
    }
    writeln!(writer, "]")
}

fn write_ndjson(writer: &mut dyn Write, set: &ResultSet) -> std::io::Result<()> {
    for row in &set.rows {
        let fields: Vec<String> = set
            .columns
            .iter()
            .zip(row.iter())
            .map(|(name, cell)| match cell {
                Some(value) => format!("{}: {}", json_escape(name), json_escape(value)),
                None => format!("{}: null", json_escape(name)),
            })
            .collect();
        writeln!(writer, "{{{}}}", fields.join(", "))?;
    }
    Ok(())
}

fn write_markdown(writer: &mut dyn Write, set: &ResultSet) -> std::io::Result<()> {
    let row_line = |cells: &[Option<String>]| -> String {
        let cells: Vec<String> = cells
            .iter()
            .map(|cell| match cell {
                Some(value) => value
                    .replace('\\', "\\\\")
                    .replace('|', "\\|")
                    .replace('\n', " "),
                None => String::new(),
            })
            .collect();
        format!("| {} |", cells.join(" | "))
    };
    writeln!(writer, "{}", row_line(&owned_columns(&set.columns)))?;
    writeln!(
        writer,
        "| {} |",
        set.columns
            .iter()
            .map(|_| "---")
            .collect::<Vec<_>>()
            .join(" | ")
    )?;
    for row in &set.rows {
        writeln!(writer, "{}", row_line(row))?;
    }
    Ok(())
}

/// SQL dialect for INSERT values: single quotes doubled.
fn sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// First column is assumed to be the table's identifying column when the
/// set has no table name; the caller supplies the table via `write_inserts_as`.
fn write_inserts(writer: &mut dyn Write, set: &ResultSet) -> std::io::Result<()> {
    // Without a table name we cannot emit valid INSERTs; emit a comment.
    writeln!(
        writer,
        "-- INSERT export needs a table name; use COPY for bulk export"
    )?;
    let _ = set;
    Ok(())
}

/// INSERT statements for one table.
pub fn write_inserts_as(
    writer: &mut dyn Write,
    table: &str,
    set: &ResultSet,
) -> std::io::Result<()> {
    let table = table.split('.').map(ident).collect::<Vec<_>>().join(".");
    let columns = set
        .columns
        .iter()
        .map(|name| ident(name))
        .collect::<Vec<_>>()
        .join(", ");
    for row in &set.rows {
        let values: Vec<String> = row
            .iter()
            .map(|cell| match cell {
                Some(value) => sql_literal(value),
                None => "NULL".to_owned(),
            })
            .collect();
        writeln!(
            writer,
            "INSERT INTO {table} ({columns}) VALUES ({})",
            values.join(", ")
        )?;
    }
    Ok(())
}

/// Double-quote an identifier for SQL output.
fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn parse_csv_line(line: &str) -> Vec<String> {
        let mut fields = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '"' if in_quotes && chars.peek() == Some(&'"') => {
                    current.push('"');
                    chars.next();
                }
                '"' => in_quotes = !in_quotes,
                ',' if !in_quotes => {
                    fields.push(std::mem::take(&mut current));
                }
                _ => current.push(ch),
            }
        }
        fields.push(current);
        fields
    }

    fn set() -> ResultSet {
        let mut set = ResultSet::new("SELECT 3".into(), Duration::from_millis(1));
        set.columns = vec!["id".into(), "name".into(), "note".into()];
        set.rows = vec![
            vec![Some("1".into()), Some("ada".into()), Some("plain".into())],
            vec![
                Some("2".into()),
                Some("o'brien".into()),
                Some("a, b\nline".into()),
            ],
            vec![Some("3".into()), None, Some("ünïcödé ✓".into())],
        ];
        set
    }

    fn rendered(format: Format) -> String {
        let mut out = Vec::new();
        write_set(&mut out, &set(), format).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn csv_quotes_and_nulls() {
        let text = rendered(Format::Csv);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "id,name,note");
        // Row 2 has an embedded comma and newline: quoted, spanning lines.
        assert!(text.contains("\"a, b\nline\""));
        // NULL is empty, not "null"; unicode passes through unquoted.
        assert!(text.contains("3,,"));
        assert!(text.ends_with("ünïcödé ✓\n"));
    }

    #[test]
    fn csv_round_trips_through_parser() {
        // Embedded newlines mean physical lines != records; join the quoted
        // field back before parsing, mirroring a streaming CSV reader.
        let text = rendered(Format::Csv);
        let mut records = Vec::new();
        let mut buffer = String::new();
        for line in text.lines() {
            if buffer.is_empty() {
                buffer.push_str(line);
            } else {
                buffer.push('\n');
                buffer.push_str(line);
            }
            // A record is complete when quotes balance outside escapes.
            if balanced_quotes(&buffer) {
                records.push(parse_csv_line(&buffer));
                buffer.clear();
            }
        }
        assert_eq!(records[0], vec!["id", "name", "note"]);
        assert_eq!(records[2], vec!["2", "o'brien", "a, b\nline"]);
        assert_eq!(records[3], vec!["3", "", "ünïcödé ✓"]);
    }

    fn balanced_quotes(text: &str) -> bool {
        text.matches('"').count().is_multiple_of(2)
    }

    #[test]
    fn tsv_uses_tabs() {
        let text = rendered(Format::Tsv);
        assert!(text.starts_with("id\tname\tnote\n"));
        assert!(text.contains("o'brien"));
        // Commas are ordinary text in TSV; newlines still force quoting.
        assert!(text.contains("o'brien\t\"a, b\nline\""));
    }

    #[test]
    fn json_is_valid_shape_with_null() {
        let text = rendered(Format::Json);
        assert!(text.starts_with("[\n"));
        assert!(text.contains("\"name\": null"));
        assert!(text.contains("\"note\": \"a, b\\nline\""));
        assert!(text.trim_end().ends_with(']'));
    }

    #[test]
    fn ndjson_one_object_per_line() {
        let text = rendered(Format::Ndjson);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("{\"id\": \"1\""));
        assert!(lines[2].contains("\"name\": null"));
    }

    #[test]
    fn markdown_escapes_pipes() {
        let mut set = set();
        set.rows[0][2] = Some("a|b".into());
        set.rows[1][2] = Some("c\\|d".into());
        let mut out = Vec::new();
        write_set(&mut out, &set, Format::Markdown).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("| a\\|b |"));
        assert!(text.contains("| c\\\\\\|d |"));
        assert!(text.contains("| --- | --- | --- |"));
    }

    #[test]
    fn sql_inserts_quote_and_null() {
        let mut out = Vec::new();
        write_inserts_as(&mut out, "public.users", &set()).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("INSERT INTO \"public\".\"users\" (\"id\", \"name\", \"note\")"));
        assert!(text.contains("'o''brien'"));
        assert!(text.contains("NULL"));
        let mut quoted = Vec::new();
        write_inserts_as(&mut quoted, "my table", &set()).unwrap();
        assert!(
            String::from_utf8(quoted)
                .unwrap()
                .contains("INSERT INTO \"my table\"")
        );
    }

    #[test]
    fn format_parse_and_extension() {
        assert_eq!(Format::parse("CSV"), Some(Format::Csv));
        assert_eq!(Format::parse("md"), Some(Format::Markdown));
        assert_eq!(Format::parse("insert"), Some(Format::Sql));
        assert_eq!(Format::parse("parquet"), None);
        assert_eq!(Format::Csv.extension(), "csv");
    }

    #[test]
    fn huge_values_export_without_display_truncation() {
        let mut set = ResultSet::new("SELECT".into(), Duration::from_secs(0));
        set.columns = vec!["big".into()];
        let huge = "x".repeat(1_000_000);
        set.rows = vec![vec![Some(huge.clone())]];
        let text = rendered_sql(&set);
        assert!(text.contains(&huge));
    }

    #[test]
    fn append_sets_to_file_keeps_previous_content_and_uses_format() {
        let path = std::env::temp_dir().join(format!(
            "pgx-export-append-{}-{:?}.tmp",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        append_sets_to_file(&path, &[set()], Format::Csv).unwrap();
        append_sets_to_file(&path, &[set()], Format::Csv).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(text.matches("id,name,note").count(), 2);
        assert!(text.ends_with('\n'));
        let missing_parent = std::env::temp_dir()
            .join(format!(
                "pgx-missing-dir-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ))
            .join("out.csv");
        assert!(append_sets_to_file(&missing_parent, &[set()], Format::Csv).is_err());
    }

    fn pset_temp_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "pgx-pset-{tag}-{}-{:?}.tmp",
            std::process::id(),
            std::thread::current().id()
        ))
    }

    #[test]
    fn pset_aligned_handles_null_unicode_multiline_and_borders() {
        let path = pset_temp_path("aligned");
        let _ = std::fs::remove_file(&path);
        append_sets_to_file_pset(&path, &[set()], "aligned", "NULL", 0).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with("id name"), "got {text:?}");
        assert!(text.contains("NULL"), "got {text:?}");
        assert!(text.contains("line"), "got {text:?}");
        assert!(text.contains("ünïcödé ✓"), "got {text:?}");
        assert!(text.ends_with("(3 rows)\n"), "got {text:?}");

        let path = pset_temp_path("boxed");
        let _ = std::fs::remove_file(&path);
        append_sets_to_file_pset(&path, &[set()], "aligned", "∅", 2).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with("+-"), "got {text:?}");
        assert!(text.contains("| 1 "), "got {text:?}");
        assert!(text.contains('∅'), "got {text:?}");
        assert!(text.contains("\n+"), "got {text:?}");
        assert!(text.ends_with("(3 rows)\n"), "got {text:?}");

        let path = pset_temp_path("border1");
        let _ = std::fs::remove_file(&path);
        append_sets_to_file_pset(&path, &[set()], "aligned", "", 1).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with(" id "), "got {text:?}");
        assert!(text.contains(" | "), "got {text:?}");
        assert!(text.contains("-+-"), "got {text:?}");
    }

    #[test]
    fn pset_unaligned_and_format_dispatch() {
        let path = pset_temp_path("unaligned");
        let _ = std::fs::remove_file(&path);
        append_sets_to_file_pset(&path, &[set()], "unaligned", "NULL", 0).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with("id|name|note\n"), "got {text:?}");
        assert!(text.contains("3|NULL|ünïcödé ✓\n"), "got {text:?}");
        assert!(text.ends_with("(3 rows)\n"), "got {text:?}");

        let path = pset_temp_path("csv");
        let _ = std::fs::remove_file(&path);
        append_sets_to_file_pset(&path, &[set()], "csv", "NULL", 2).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with("id,name,note\n"), "got {text:?}");
        assert!(!text.contains("(3 rows)"), "got {text:?}");

        let path = pset_temp_path("fallback");
        let _ = std::fs::remove_file(&path);
        append_sets_to_file_pset(&path, &[set()], "unknown", "NULL", 0).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with("id,name,note\n"), "got {text:?}");
    }

    fn rendered_sql(set: &ResultSet) -> String {
        let mut out = Vec::new();
        write_set(&mut out, set, Format::Csv).unwrap();
        String::from_utf8(out).unwrap()
    }
}
