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

    /// Record a statement. Duplicate (sql, connection) replaces the old
    /// entry in place (psql keeps the newest occurrence position).
    pub fn record(&mut self, entry: HistoryEntry) {
        let key = (entry.sql.clone(), entry.connection.clone());
        if let Some(index) = self.seen.get(&key).copied()
            && index < self.entries.len()
        {
            self.entries[index] = entry;
            return;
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
    /// silent: history must never break a query.
    pub fn append(path: &PathBuf, entry: &HistoryEntry) {
        let Some(parent) = path.parent() else { return };
        let _ = fs::create_dir_all(parent);
        let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
            return;
        };
        if let Ok(line) = serde_json::to_string(entry) {
            let _ = writeln!(file, "{line}");
        }
    }

    /// Default history path.
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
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
            out.extend_from_slice(b"://");
            i += 3;
            let start = i;
            while i < bytes.len() && bytes[i] != b'@' {
                i += 1;
            }
            let userinfo = &bytes[start..i];
            match userinfo.iter().position(|&byte| byte == b':') {
                Some(colon) => {
                    out.extend_from_slice(&userinfo[..colon]);
                    out.extend_from_slice(b":***");
                }
                None => out.extend_from_slice(userinfo),
            }
            if i < bytes.len() {
                out.push(b'@');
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
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let has_equals = j < bytes.len() && bytes[j] == b'=';
            if has_equals {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            }
            if j < bytes.len() && bytes[j] == b'\'' {
                out.extend_from_slice(&bytes[i..i + keyword.len()]);
                if has_equals {
                    out.push(b'=');
                }
                j += 1;
                while j < bytes.len() && bytes[j] != b'\'' {
                    j += 1;
                }
                if j < bytes.len() {
                    j += 1;
                }
                out.extend_from_slice(b"'***'");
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
        }
    }

    #[test]
    fn record_and_dedupe() {
        let mut history = History::default();
        history.record(entry("select 1", "conn-a"));
        history.record(entry("select 2", "conn-a"));
        assert_eq!(history.len(), 2);
        // Duplicate replaces in place.
        history.record(entry("select 1", "conn-a"));
        assert_eq!(history.len(), 2);
        assert_eq!(history.entries()[0].sql, "select 1");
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
        assert_eq!(
            history.entries().last().map(|e| e.sql.clone()),
            Some(format!("select {}", MAX_ENTRIES + 9))
        );
    }
}
