//! Append-only JSONL query history with dedupe, plus password masking.
//!
//! The file lives at `$XDG_DATA_HOME/pgx/history.jsonl` (fallback
//! `~/.local/share/pgx/history.jsonl`). One JSON object per line; the whole
//! file loads into memory on start and filters run off the reducer path.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
};

/// Cap on in-memory entries; older lines are dropped on load.
pub const MAX_ENTRIES: usize = 100_000;

/// Cap on lines kept in the JSONL file; compaction rewrites older entries.
pub const MAX_FILE_LINES: usize = 10_000;

/// One recorded statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// The SQL text, with passwords masked.
    pub sql: String,
    /// Connection tag, e.g. the masked connection string.
    pub connection: String,
    /// RFC 3339-ish timestamp (seconds since epoch for simplicity).
    pub at: u64,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
    /// Whether the statement succeeded.
    pub success: bool,
    /// Error message when `success` is false.
    #[serde(default)]
    pub error: Option<String>,
    /// Rows returned/affected when available.
    #[serde(default)]
    pub rows: Option<usize>,
    /// Pinned/favorite entry for this connection.
    #[serde(default)]
    pub pinned: bool,
}

/// In-memory history: dedupe by (sql, connection), keep newest order.
#[derive(Debug, Clone, Default)]
pub struct History {
    entries: Vec<HistoryEntry>,
    seen: std::collections::HashMap<(String, String), usize>,
}

impl History {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Entries for one connection tag, newest first.
    pub fn for_connection(&self, connection: &str) -> Vec<&HistoryEntry> {
        self.entries
            .iter()
            .rev()
            .filter(|entry| entry.connection == connection)
            .collect()
    }

    /// Record a statement. Duplicate `(sql, connection)` entries move to the
    /// front (newest position) with their updated timestamp/duration/status.
    pub fn record(&mut self, entry: HistoryEntry) {
        let key = (entry.sql.clone(), entry.connection.clone());
        if let Some(index) = self.seen.remove(&key)
            && index < self.entries.len()
        {
            self.entries.remove(index);
            for (i, old) in self.entries.iter().enumerate().skip(index) {
                self.seen
                    .insert((old.sql.clone(), old.connection.clone()), i);
            }
        }
        let index = self.entries.len();
        self.seen.insert(key, index);
        self.entries.push(entry);
        if self.entries.len() > MAX_ENTRIES {
            // Drop the oldest; rebuild the index.
            self.entries.remove(0);
            self.seen.clear();
            for (index, entry) in self.entries.iter().enumerate() {
                self.seen
                    .insert((entry.sql.clone(), entry.connection.clone()), index);
            }
        }
    }

    /// Toggle the pinned flag for `(sql, connection)`; returns the new state.
    pub fn toggle_pin(&mut self, sql: &str, connection: &str) -> Option<bool> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.sql == sql && entry.connection == connection)?;
        entry.pinned = !entry.pinned;
        Some(entry.pinned)
    }

    /// Rewrite the whole history file (used when pin state changes).
    pub fn rewrite(&self, path: &PathBuf) -> Result<(), String> {
        let Some(parent) = path.parent() else {
            return Err("no history directory".into());
        };
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(path)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        for entry in &self.entries {
            let line = serde_json::to_string(entry).map_err(|error| error.to_string())?;
            writeln!(file, "{line}")
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        }
        Ok(())
    }

    /// Load a history file, skipping malformed lines.
    pub fn load(path: &PathBuf) -> Self {
        let mut history = Self::default();
        let Ok(file) = fs::File::open(path) else {
            return history;
        };
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<HistoryEntry>(&line) {
                history.record(entry);
            }
        }
        history
    }

    /// Append one entry to the file (create if missing). Failures are
    /// silent: history must never break a query. Compacts when the file
    /// exceeds [`MAX_FILE_LINES`], deduping and trimming oldest entries.
    pub fn append(path: &PathBuf, entry: &HistoryEntry) {
        Self::append_with_limit(path, entry, MAX_FILE_LINES);
    }

    fn append_with_limit(path: &PathBuf, entry: &HistoryEntry, max_lines: usize) {
        let Some(parent) = path.parent() else { return };
        let _ = fs::create_dir_all(parent);
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let Ok(mut file) = options.open(path) else {
            return;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        if let Ok(line) = serde_json::to_string(entry) {
            let _ = writeln!(file, "{line}");
        }
        drop(file);
        Self::compact_if_needed(path, max_lines);
    }

    fn compact_if_needed(path: &PathBuf, max_lines: usize) {
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        let lines = text.lines().filter(|line| !line.trim().is_empty()).count();
        if lines <= max_lines {
            return;
        }
        let mut history = Self::load(path);
        if history.entries.len() > max_lines {
            let drop = history.entries.len() - max_lines;
            history.entries.drain(0..drop);
            history.seen.clear();
            for (index, item) in history.entries.iter().enumerate() {
                history
                    .seen
                    .insert((item.sql.clone(), item.connection.clone()), index);
            }
        }
        let _ = history.rewrite(path);
    }

    /// Default history path.
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| PathBuf::from(home).join(".local").join("share"))
            })?;
        Some(base.join("pgx").join("history.jsonl"))
    }
}

/// Mask secrets in SQL text before persistence.
///
/// Known shapes: `postgres://user:pass@host` and `password = 'secret'` /
/// `password='secret'` / `identified by 'secret'` in connection strings.
/// Everything else is left alone: SQL itself is assumed secret-free by the
/// operator, and over-masking would corrupt recorded statements.
pub fn mask_secrets(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // URL passwords: scheme://user:password@host
        if bytes[i..].starts_with(b"://") {
            let start = i + 3;
            let mut j = start;
            let mut at = None;
            while j < bytes.len()
                && !bytes[j].is_ascii_whitespace()
                && !matches!(bytes[j], b'/' | b'?' | b'#' | b'\'' | b'"')
            {
                if bytes[j] == b'@' {
                    at = Some(j);
                    break;
                }
                j += 1;
            }
            out.extend_from_slice(b"://");
            if let Some(at) = at {
                let userinfo = &bytes[start..at];
                match userinfo.iter().position(|&byte| byte == b':') {
                    Some(colon) => {
                        out.extend_from_slice(&userinfo[..colon]);
                        out.extend_from_slice(b":***");
                    }
                    None => out.extend_from_slice(userinfo),
                }
                out.push(b'@');
                i = at + 1;
            } else {
                i = start;
            }
            continue;
        }
        // URL query password: ?password=secret / &password=secret
        if matches!(bytes[i], b'?' | b'&')
            && starts_with_ignore_ascii_case(&bytes[i + 1..], b"password=")
        {
            out.push(bytes[i]);
            out.extend_from_slice(b"password=***");
            i += 1 + b"password=".len();
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'&' | b'\'' | b'"')
            {
                i += 1;
            }
            continue;
        }
        // password='...' / password = '...' / identified by '...'
        let rest = &bytes[i..];
        let keyword: Option<&[u8]> = if starts_with_ignore_ascii_case(rest, b"password") {
            Some(b"password")
        } else if starts_with_ignore_ascii_case(rest, b"identified by") {
            Some(b"identified by")
        } else {
            None
        };
        if let Some(keyword) = keyword {
            let mut j = i + keyword.len();
            skip_sql_gap(bytes, &mut j);
            let has_equals = j < bytes.len() && bytes[j] == b'=';
            if has_equals {
                j += 1;
                skip_sql_gap(bytes, &mut j);
            }
            if bytes.get(j) == Some(&b'$')
                && let Some(tag_end) = dollar_tag_end(bytes, j)
            {
                let tag = &bytes[j..tag_end];
                let mut end = tag_end;
                while end + tag.len() <= bytes.len() {
                    if &bytes[end..end + tag.len()] == tag {
                        end += tag.len();
                        break;
                    }
                    end += 1;
                }
                out.extend_from_slice(&bytes[i..i + keyword.len()]);
                if has_equals {
                    out.push(b'=');
                }
                out.extend_from_slice(tag);
                out.extend_from_slice(b"***");
                out.extend_from_slice(tag);
                i = end;
                continue;
            }
            let escape_prefix = (bytes.get(j).is_some_and(|b| matches!(b, b'E' | b'e'))
                && bytes.get(j + 1) == Some(&b'\''))
            .then(|| bytes[j]);
            let mut quote_at = j + usize::from(escape_prefix.is_some());
            if bytes.get(quote_at) == Some(&b'\'') {
                out.extend_from_slice(&bytes[i..i + keyword.len()]);
                if has_equals {
                    out.push(b'=');
                }
                if let Some(prefix) = escape_prefix {
                    out.push(prefix);
                }
                out.extend_from_slice(b"'***'");
                quote_at += 1;
                while quote_at < bytes.len() {
                    if escape_prefix.is_some() && bytes[quote_at] == b'\\' {
                        quote_at = (quote_at + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[quote_at] == b'\'' {
                        if bytes.get(quote_at + 1) == Some(&b'\'') {
                            quote_at += 2;
                            continue;
                        }
                        quote_at += 1;
                        break;
                    }
                    quote_at += 1;
                }
                i = quote_at;
                continue;
            }
            if has_equals {
                // Unquoted conninfo password=secret.
                out.extend_from_slice(&bytes[i..i + keyword.len()]);
                out.extend_from_slice(b"=***");
                while j < bytes.len()
                    && !bytes[j].is_ascii_whitespace()
                    && !matches!(bytes[j], b';' | b'&' | b'\'' | b'"' | b')')
                {
                    j += 1;
                }
                i = j;
                continue;
            }
            // Not a quoted password clause: copy the keyword and continue
            // scanning right after it (whitespace is preserved verbatim).
            out.extend_from_slice(&bytes[i..i + keyword.len()]);
            i += keyword.len();
            continue;
        }
        // Copy raw bytes so multi-byte UTF-8 scalars stay intact.
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| sql.to_owned())
}

fn starts_with_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn skip_sql_gap(bytes: &[u8], j: &mut usize) {
    loop {
        while *j < bytes.len() && bytes[*j].is_ascii_whitespace() {
            *j += 1;
        }
        if bytes.get(*j..*j + 2) == Some(b"/*") {
            *j += 2;
            while *j + 1 < bytes.len() && &bytes[*j..*j + 2] != b"*/" {
                *j += 1;
            }
            *j = (*j + 2).min(bytes.len());
            continue;
        }
        if bytes.get(*j..*j + 2) == Some(b"--") {
            while *j < bytes.len() && bytes[*j] != b'\n' {
                *j += 1;
            }
            continue;
        }
        break;
    }
}

fn dollar_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + 1;
    if bytes.get(j) == Some(&b'$') {
        return Some(j + 1);
    }
    if !bytes
        .get(j)
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        return None;
    }
    j += 1;
    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    (bytes.get(j) == Some(&b'$')).then_some(j + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(sql: &str, connection: &str) -> HistoryEntry {
        HistoryEntry {
            sql: sql.to_owned(),
            connection: connection.to_owned(),
            at: 1_700_000_000,
            duration_ms: 5,
            success: true,
            error: None,
            rows: None,
            pinned: false,
        }
    }

    #[test]
    fn record_and_dedupe() {
        let mut history = History::default();
        history.record(entry("select 1", "conn-a"));
        history.record(entry("select 2", "conn-a"));
        assert_eq!(history.len(), 2);
        let mut rerun = entry("select 1", "conn-a");
        rerun.at = 1_700_000_123;
        rerun.duration_ms = 42;
        rerun.success = false;
        history.record(rerun);
        assert_eq!(history.len(), 2);
        // Rerun moves to newest position with its updated metadata.
        assert_eq!(history.entries()[0].sql, "select 2");
        assert_eq!(history.entries()[1].sql, "select 1");
        assert_eq!(history.entries()[1].at, 1_700_000_123);
        assert_eq!(history.entries()[1].duration_ms, 42);
        assert!(!history.entries()[1].success);
        assert_eq!(history.entries()[0].sql, "select 2");
        // Next filtered view (newest first) shows the rerun first.
        assert_eq!(history.for_connection("conn-a")[0].sql, "select 1");
    }

    #[test]
    fn dedupe_is_per_connection() {
        let mut history = History::default();
        history.record(entry("select 1", "conn-a"));
        history.record(entry("select 1", "conn-b"));
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn for_connection_filters_and_reverses() {
        let mut history = History::default();
        history.record(entry("select 1", "conn-a"));
        history.record(entry("select 2", "conn-b"));
        history.record(entry("select 3", "conn-a"));
        let filtered = history.for_connection("conn-a");
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].sql, "select 3");
    }

    #[test]
    fn append_and_load_round_trip() {
        let dir = std::env::temp_dir().join("pgx_history_test_round_trip");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("history.jsonl");
        let mut history = History::default();
        history.record(entry("select 1", "conn-a"));
        history.record(entry("select 2", "conn-a"));
        for entry in history.entries() {
            History::append(&path, entry);
        }
        let loaded = History::load(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.entries()[1].sql, "select 2");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_compacts_when_file_exceeds_line_cap() {
        let dir = std::env::temp_dir().join(format!(
            "pgx_history_compaction-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("history.jsonl");
        for i in 0..4 {
            History::append_with_limit(&path, &entry(&format!("select {i}"), "c"), 3);
        }
        let lines = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        assert_eq!(lines, 3);
        let loaded = History::load(&path);
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded.entries()[0].sql, "select 1");
        assert_eq!(loaded.entries()[2].sql, "select 3");

        // Duplicate lines compact even when unique count stays small.
        for _ in 0..3 {
            History::append_with_limit(&path, &entry("select 1", "c"), 2);
        }
        let lines = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        assert!(lines <= 2, "lines: {lines}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_creates_private_file_and_preserves_lines() {
        let dir = std::env::temp_dir().join(format!(
            "pgx_history_append_private-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("history.jsonl");
        History::append(&path, &entry("select 1", "c"));
        History::append(&path, &entry("select 2", "c"));
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            History::append(&path, &entry("select 3", "c"));
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "mode {mode:o}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_skips_malformed_lines() {
        let dir = std::env::temp_dir().join("pgx_history_test_malformed");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.jsonl");
        fs::write(
            &path,
            "not json\n{\"sql\":\"select 1\",\"connection\":\"c\",\"at\":1,\"duration_ms\":1,\"success\":true}\n",
        )
        .unwrap();
        let loaded = History::load(&path);
        assert_eq!(loaded.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn masks_url_passwords() {
        let masked = mask_secrets("postgres://user:secret@host/db");
        assert!(!masked.contains("secret"));
        assert!(masked.contains("user:***@"));
    }

    #[test]
    fn masks_password_clause() {
        let masked = mask_secrets("ALTER ROLE x WITH PASSWORD 'hunter2'");
        assert!(!masked.contains("hunter2"));
        let masked2 = mask_secrets("create role x identified by 'pw' login");
        assert!(!masked2.contains("'pw'"));
    }

    #[test]
    fn leaves_plain_sql_alone() {
        let sql = "select * from users where id = 1";
        assert_eq!(mask_secrets(sql), sql);
    }

    #[test]
    fn masks_escape_strings_doubled_quotes_and_query_passwords() {
        let masked = mask_secrets("ALTER ROLE x PASSWORD E'hunter2'");
        assert!(!masked.contains("hunter2"), "{masked}");
        assert!(masked.contains("***"));

        let masked = mask_secrets("ALTER ROLE x PASSWORD 'it''s-secret'");
        assert!(!masked.contains("secret"), "{masked}");
        assert!(masked.contains("'***'"));

        let masked = mask_secrets("set password='it''s-secret' login");
        assert!(!masked.contains("secret"), "{masked}");

        let masked = mask_secrets("postgres://host/db?password=querysecret&sslmode=require");
        assert!(!masked.contains("querysecret"), "{masked}");
        assert!(masked.contains("password=***"));
        assert!(masked.contains("sslmode=require"));

        let masked = mask_secrets("host=db password=plainsecret user=ada");
        assert!(!masked.contains("plainsecret"), "{masked}");
        assert!(masked.contains("password=***"));

        let masked = mask_secrets("ALTER ROLE x PASSWORD /* comment */ 'hunter2'");
        assert!(!masked.contains("hunter2"), "{masked}");
        let masked = mask_secrets("ALTER ROLE x PASSWORD $$hunter2$$");
        assert!(!masked.contains("hunter2"), "{masked}");
        assert!(masked.contains("$$***$$"), "{masked}");
        let masked = mask_secrets("ALTER ROLE x PASSWORD $tag$hunter2$tag$");
        assert!(!masked.contains("hunter2"), "{masked}");
    }

    #[test]
    fn preserves_unicode_sql_without_panicking() {
        let sql = "select '漢字テスト' as cjk, '🙂' as emoji";
        assert_eq!(mask_secrets(sql), sql);
        let mixed = "select '漢字' from t where password = '秘密'";
        let masked = mask_secrets(mixed);
        assert!(!masked.contains("秘密"));
        assert!(masked.contains("select '漢字' from t where password='***'"));
    }

    #[test]
    fn password_without_quoted_value_is_not_mangled() {
        assert_eq!(
            mask_secrets("select password from users"),
            "select password from users"
        );
    }

    #[test]
    fn caps_at_max_entries() {
        let mut history = History::default();
        for i in 0..(MAX_ENTRIES + 10) {
            history.record(entry(&format!("select {i}"), "c"));
        }
        assert_eq!(history.len(), MAX_ENTRIES);
        // Oldest dropped, newest kept.
        assert_eq!(history.entries()[0].sql, "select 10");
        assert_eq!(
            history.entries().last().map(|e| e.sql.clone()),
            Some(format!("select {}", MAX_ENTRIES + 9))
        );
        // Dedupe still works after eviction.
        let mut rerun = entry("select 10", "c");
        rerun.at = 1_700_000_999;
        history.record(rerun);
        assert_eq!(history.len(), MAX_ENTRIES);
        assert_eq!(history.entries().last().unwrap().sql, "select 10");
        assert_eq!(history.entries().last().unwrap().at, 1_700_000_999);
    }
}
