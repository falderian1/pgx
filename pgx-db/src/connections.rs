//! Saved connections: named entries persisted to
//! `$XDG_CONFIG_HOME/pgx/connections.toml` (fallback `~/.config/pgx/`).
//!
//! Passwords are stored (the user opted in) but the file is written
//! `0600` and tightened on every save. Entries without a password fall
//! back to `.pgpass` / `PGPASSWORD` at connect time, like libpq.

use crate::config::{ConnectionConfig, SslMode};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// One named connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedConnection {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    pub dbname: String,
    #[serde(default = "default_sslmode")]
    pub sslmode: SslMode,
}

fn default_sslmode() -> SslMode {
    SslMode::Prefer
}

impl SavedConnection {
    /// Short `user@host:port/db` handle, password-free: used to tell
    /// whether an entry is the live connection.
    pub fn handle(&self) -> String {
        format!("{}@{}:{}/{}", self.user, self.host, self.port, self.dbname)
    }

    /// Build a connectable config. Falls back to `.pgpass` when no
    /// password is stored.
    pub fn to_config(&self) -> ConnectionConfig {
        let mut config = ConnectionConfig {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            password: self.password.clone(),
            dbname: self.dbname.clone(),
            sslmode: self.sslmode,
        };
        if config.password.is_none() {
            config.password = std::env::var("PGPASSWORD")
                .ok()
                .filter(|value| !value.is_empty());
        }
        if config.password.is_none() {
            config.load_pgpass();
        }
        config
    }

    /// Round-trip URL including the password, as typed into the form's
    /// `url` row and accepted by `:conn add <url>`.
    pub fn url(&self) -> String {
        let user = percent_encode(&self.user);
        let credentials = match &self.password {
            Some(password) => format!("{}:{}@", user, percent_encode(password)),
            None => format!("{user}@"),
        };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host.trim_matches(['[', ']']))
        } else {
            percent_encode(&self.host)
        };
        format!(
            "postgres://{}{}:{}/{}?sslmode={}",
            credentials,
            host,
            self.port,
            percent_encode(&self.dbname),
            self.sslmode.label()
        )
    }

    /// Validate form-ish input; mirrors the Connections-page form rules.
    pub fn new(
        name: &str,
        host: &str,
        port: u16,
        user: &str,
        password: Option<String>,
        dbname: &str,
        sslmode: SslMode,
    ) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("name is required".into());
        }
        if !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err("name: letters, digits, - _ . only".into());
        }
        if host.trim().is_empty() {
            return Err("host is required".into());
        }
        if port == 0 {
            return Err("port must be 1-65535".into());
        }
        if user.trim().is_empty() {
            return Err("user is required".into());
        }
        Ok(Self {
            name: name.to_owned(),
            host: host.trim().to_owned(),
            port,
            user: user.trim().to_owned(),
            password,
            dbname: if dbname.trim().is_empty() {
                user.trim().to_owned()
            } else {
                dbname.trim().to_owned()
            },
            sslmode,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ConnectionsFile {
    #[serde(default)]
    connection: Vec<SavedConnection>,
}

/// Ordered saved connections, unique by name.
#[derive(Debug, Clone, Default)]
pub struct Connections {
    entries: Vec<SavedConnection>,
    load_error: bool,
}

impl Connections {
    pub fn entries(&self) -> &[SavedConnection] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&SavedConnection> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Insert or replace by name (position kept on replace).
    pub fn upsert(&mut self, entry: SavedConnection) {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.name == entry.name) {
            *existing = entry;
        } else {
            self.entries.push(entry);
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.name != name);
        self.entries.len() != before
    }

    /// Load the store; missing or malformed file yields an empty store.
    pub fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(_) => {
                return Self {
                    entries: Vec::new(),
                    load_error: true,
                };
            }
        };
        let Ok(file) = toml::from_str::<ConnectionsFile>(&text) else {
            return Self {
                entries: Vec::new(),
                load_error: true,
            };
        };
        Self {
            entries: file.connection,
            load_error: false,
        }
    }

    /// Persist the store with `0600` permissions (tightened even when
    /// the file already exists with wider permissions).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if self.load_error && path.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "refusing to overwrite malformed connections.toml; fix or remove it first",
            ));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(&ConnectionsFile {
            connection: self.entries.clone(),
        })
        .map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        write_private(&tmp, &text)?;
        fs::rename(&tmp, path)?;
        restrict(path);
        Ok(())
    }

    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("pgx").join("connections.toml"))
    }
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    restrict(path);
    Ok(())
}

fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Connections, SavedConnection};
    use crate::config::SslMode;
    use std::fs;

    fn entry(name: &str) -> SavedConnection {
        SavedConnection::new(
            name,
            "db.internal",
            5432,
            "ada",
            Some("secret".into()),
            "app",
            SslMode::Require,
        )
        .expect("valid entry")
    }

    #[test]
    fn url_round_trips_through_from_url() {
        let entry = entry("dev");
        let url = entry.url();
        assert_eq!(
            url,
            "postgres://ada:secret@db.internal:5432/app?sslmode=require"
        );
        let config = crate::config::ConnectionConfig::from_url(&url).expect("parses back");
        assert_eq!(config.host, entry.host);
        assert_eq!(config.port, entry.port);
        assert_eq!(config.user, entry.user);
        assert_eq!(config.password, entry.password);
        assert_eq!(config.dbname, entry.dbname);
        assert_eq!(config.sslmode, entry.sslmode);
    }

    #[test]
    fn url_encodes_special_characters_and_ipv6_hosts() {
        let entry = SavedConnection::new(
            "special",
            "::1",
            5432,
            "a@b",
            Some("p@ss:/w rd".into()),
            "app db",
            SslMode::VerifyFull,
        )
        .expect("valid entry");
        let url = entry.url();
        assert!(url.starts_with("postgres://a%40b:p%40ss%3A%2Fw%20rd@[::1]:5432/"));
        assert!(url.ends_with("?sslmode=verify-full"));
        let config = crate::config::ConnectionConfig::from_url(&url).expect("parses back");
        assert_eq!(config.host, "::1");
        assert_eq!(config.user, "a@b");
        assert_eq!(config.password.as_deref(), Some("p@ss:/w rd"));
        assert_eq!(config.dbname, "app db");
        assert_eq!(config.sslmode, SslMode::VerifyFull);
    }

    #[test]
    fn url_without_password_omits_it() {
        let entry = SavedConnection::new(
            "dev",
            "localhost",
            5432,
            "ada",
            None,
            "app",
            SslMode::Prefer,
        )
        .unwrap();
        assert_eq!(
            entry.url(),
            "postgres://ada@localhost:5432/app?sslmode=prefer"
        );
    }

    #[test]
    fn upsert_replaces_by_name_and_remove_works() {
        let mut store = Connections::default();
        store.upsert(entry("dev"));
        store.upsert(entry("prod"));
        let mut changed = entry("dev");
        changed.host = "other".into();
        store.upsert(changed);
        assert_eq!(store.len(), 2);
        assert_eq!(store.get("dev").map(|e| e.host.as_str()), Some("other"));
        assert!(store.remove("prod"));
        assert!(!store.remove("prod"));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn validation_rejects_bad_fields() {
        assert!(SavedConnection::new("", "h", 5432, "u", None, "d", SslMode::Prefer).is_err());
        assert!(SavedConnection::new("a b", "h", 5432, "u", None, "d", SslMode::Prefer).is_err());
        assert!(SavedConnection::new("a", "", 5432, "u", None, "d", SslMode::Prefer).is_err());
        assert!(SavedConnection::new("a", "h", 0, "u", None, "d", SslMode::Prefer).is_err());
        assert!(SavedConnection::new("a", "h", 5432, "", None, "d", SslMode::Prefer).is_err());
        // Empty dbname defaults to user.
        let e = SavedConnection::new("a", "h", 5432, "u", None, "", SslMode::Prefer).unwrap();
        assert_eq!(e.dbname, "u");
    }

    #[test]
    fn save_load_round_trip_with_private_perms() {
        let dir = std::env::temp_dir().join("pgx_connections_test_round_trip");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("connections.toml");
        let mut store = Connections::default();
        let mut dev = entry("dev");
        dev.password = None;
        store.upsert(dev);
        store.upsert(entry("prod"));
        store.save(&path).expect("save");
        let loaded = Connections::load(&path);
        assert_eq!(loaded.entries(), store.entries());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "mode {mode:o}");
        }
        // Re-saving over a loosened file tightens it again.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            loaded.save(&path).unwrap();
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_or_malformed_is_empty() {
        assert!(Connections::load(std::path::Path::new("/nonexistent/pgx.toml")).is_empty());
        let dir = std::env::temp_dir().join(format!(
            "pgx_connections_test_bad-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("connections.toml");
        fs::write(&path, "not = [valid").unwrap();
        let loaded = Connections::load(&path);
        assert!(loaded.is_empty());
        // Saving over a malformed store is refused instead of silently
        // destroying the user's file.
        assert!(loaded.save(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "not = [valid");
        let _ = fs::remove_dir_all(&dir);
    }
}
