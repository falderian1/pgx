use crate::error::DbError;
use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SslMode {
    Disable,
    Prefer,
    Require,
    VerifyFull,
}

impl SslMode {
    /// Canonical config-file spelling (`verify-full`, not `verifyfull`).
    pub fn label(self) -> &'static str {
        match self {
            SslMode::Disable => "disable",
            SslMode::Prefer => "prefer",
            SslMode::Require => "require",
            SslMode::VerifyFull => "verify-full",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DbError> {
        match value.to_ascii_lowercase().as_str() {
            "disable" => Ok(Self::Disable),
            "prefer" => Ok(Self::Prefer),
            "require" => Ok(Self::Require),
            "verify-full" | "verifyfull" => Ok(Self::VerifyFull),
            other => Err(DbError::UnsupportedSslMode(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConnectionConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub dbname: String,
    pub sslmode: SslMode,
}

impl ConnectionConfig {
    /// psql-like defaults from `PG*` env vars; invalid `PGSERVICE`/`PGSSLMODE`
    /// are surfaced instead of silently falling back to plaintext defaults.
    pub fn from_env_checked() -> Result<Self, DbError> {
        Self::from_parts(Params::default())
    }

    /// Parse a URL (`postgres://...`) or libpq keyword string
    /// (`host=... user=... dbname=...`), honoring `service=` / `PGSERVICE`.
    pub fn from_url(url: &str) -> Result<Self, DbError> {
        let trimmed = url.trim();
        if trimmed.starts_with("postgres://") || trimmed.starts_with("postgresql://") {
            let params = parse_url_params(trimmed)?;
            if params.host.is_none()
                && params.service.is_none()
                && !trimmed.starts_with("postgres:///")
                && !trimmed.starts_with("postgresql:///")
            {
                return Err(DbError::msg("connect url: host is missing"));
            }
            Self::from_parts(params)
        } else if trimmed.contains('=') {
            Self::from_parts(parse_keyword_params(trimmed)?)
        } else {
            Err(DbError::InvalidConnection)
        }
    }

    /// Resolve a `\c` / `:connect` target: a URL, keyword string, or a bare
    /// database name reusing the current host/user/password.
    pub fn from_target(input: &str, current: Option<&Self>) -> Result<Self, DbError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(DbError::InvalidConnection);
        }
        if trimmed.starts_with("postgres://")
            || trimmed.starts_with("postgresql://")
            || trimmed.contains('=')
        {
            return Self::from_url(trimmed);
        }
        let Some(current) = current else {
            return Err(DbError::InvalidConnection);
        };
        let mut next = current.clone();
        next.dbname = trimmed.to_owned();
        next.load_pgpass();
        Ok(next)
    }

    fn from_parts(params: Params) -> Result<Self, DbError> {
        let service_name = params.service.clone().or_else(|| env_nonempty("PGSERVICE"));
        let service = match service_name {
            Some(name) => service_params(&name)?,
            None => Params::default(),
        };
        let host = params
            .host
            .or(service.host)
            .or_else(|| env_nonempty("PGHOST"))
            .unwrap_or_else(|| "localhost".into());
        let port = params
            .port
            .or(service.port)
            .or_else(|| env_nonempty("PGPORT").and_then(|value| value.parse().ok()))
            .unwrap_or(5432);
        let user = params
            .user
            .or(service.user)
            .or_else(|| env_nonempty("PGUSER"))
            .or_else(|| env_nonempty("USER"))
            .unwrap_or_else(|| "postgres".into());
        let dbname = params
            .dbname
            .or(service.dbname)
            .or_else(|| env_nonempty("PGDATABASE"))
            .unwrap_or_else(|| user.clone());
        let password = params
            .password
            .or(service.password)
            .or_else(|| env_nonempty("PGPASSWORD"));
        let sslmode = match params.sslmode.or(service.sslmode) {
            Some(mode) => mode,
            None => match env_nonempty("PGSSLMODE") {
                Some(value) => SslMode::parse(&value)?,
                None => SslMode::Prefer,
            },
        };
        let mut config = Self {
            host,
            port,
            user,
            password,
            dbname,
            sslmode,
        };
        config.load_pgpass();
        Ok(config)
    }

    /// Fill a missing password from `~/.pgpass`.
    pub fn load_pgpass(&mut self) {
        if self.password.is_some() {
            return;
        }
        let Some(path) = pgpass_path() else { return };
        if !pgpass_permissions_ok(&path) {
            return;
        }
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        self.password = pgpass_password(&text, &self.host, self.port, &self.dbname, &self.user);
    }

    pub fn masked(&self) -> String {
        let credentials = if self.password.is_some() {
            format!("{}:***@", self.user)
        } else {
            format!("{}@", self.user)
        };
        format!(
            "postgres://{}{}:{}/{}",
            credentials, self.host, self.port, self.dbname
        )
    }

    /// Stable history identity: host/user/port/db/sslmode, no credentials.
    /// Distinct sslmode or user connections get separate history tags.
    pub fn identity(&self) -> String {
        format!(
            "{}@{}:{}/{}?sslmode={}",
            self.user,
            self.host,
            self.port,
            self.dbname,
            self.sslmode.label()
        )
    }

    pub fn to_tokio_config(&self) -> tokio_postgres::Config {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&self.host)
            .port(self.port)
            .user(&self.user)
            .dbname(&self.dbname);
        config.ssl_mode(match self.sslmode {
            SslMode::Disable => tokio_postgres::config::SslMode::Disable,
            SslMode::Prefer => tokio_postgres::config::SslMode::Prefer,
            SslMode::Require | SslMode::VerifyFull => tokio_postgres::config::SslMode::Require,
        });
        if let Some(password) = &self.password {
            config.password(password);
        }
        config
    }
}

fn pgpass_path() -> Option<PathBuf> {
    env::var_os("PGPASSFILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".pgpass"))
        })
}

fn pgpass_permissions_ok(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|meta| meta.permissions().mode() & 0o077 == 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// Parse one libpq `.pgpass` line, honoring `\:` and `\\` escapes.
fn split_pgpass_line(line: &str) -> Option<Vec<String>> {
    let mut fields = Vec::with_capacity(5);
    let mut current = String::new();
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(next @ (':' | '\\')) => current.push(next),
                Some(other) => {
                    current.push('\\');
                    current.push(other);
                }
                None => current.push('\\'),
            },
            ':' if fields.len() < 4 => fields.push(std::mem::take(&mut current)),
            ':' => current.push(':'),
            _ => current.push(ch),
        }
    }
    fields.push(current);
    (fields.len() == 5).then_some(fields)
}

fn pgpass_password(text: &str, host: &str, port: u16, dbname: &str, user: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(fields) = split_pgpass_line(line) else {
            continue;
        };
        if matches_field(&fields[0], host)
            && matches_field(&fields[1], &port.to_string())
            && matches_field(&fields[2], dbname)
            && matches_field(&fields[3], user)
        {
            return Some(fields[4].clone());
        }
    }
    None
}

fn matches_field(pattern: &str, value: &str) -> bool {
    pattern == "*" || pattern == value
}

#[derive(Debug, Default)]
struct Params {
    host: Option<String>,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
    dbname: Option<String>,
    sslmode: Option<SslMode>,
    service: Option<String>,
}

impl Params {
    fn apply(&mut self, key: &str, value: String) -> Result<(), DbError> {
        match key.trim().to_ascii_lowercase().as_str() {
            "host" => self.host = Some(value),
            "port" => {
                self.port = Some(
                    value
                        .parse::<u16>()
                        .map_err(|_| DbError::InvalidConnection)?,
                )
            }
            "user" => self.user = Some(value),
            "password" => self.password = Some(value),
            "dbname" => self.dbname = Some(value),
            "sslmode" => self.sslmode = Some(SslMode::parse(&value)?),
            "service" => self.service = Some(value),
            _ => {}
        }
        Ok(())
    }
}

fn env_nonempty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = |byte: u8| (byte as char).to_digit(16);
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_url_params(url: &str) -> Result<Params, DbError> {
    let rest = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"))
        .ok_or(DbError::InvalidConnection)?;
    let (before_query, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, tail) = before_query.split_once('/').unwrap_or((before_query, ""));
    let (userinfo, hostport) = authority
        .rsplit_once('@')
        .map(|(user, host)| (Some(user), host))
        .unwrap_or((None, authority));
    let mut params = Params::default();
    if let Some(info) = userinfo.filter(|info| !info.is_empty()) {
        match info.split_once(':') {
            Some((user, password)) => {
                params.user = Some(percent_decode(user));
                params.password = Some(percent_decode(password));
            }
            None => params.user = Some(percent_decode(info)),
        }
    }
    if !hostport.is_empty() {
        let (host, port) = if let Some(rest) = hostport.strip_prefix('[') {
            let (host, after) = rest.split_once(']').ok_or(DbError::InvalidConnection)?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(
                    port.parse::<u16>()
                        .map_err(|_| DbError::InvalidConnection)?,
                ),
                None if after.is_empty() => None,
                None => return Err(DbError::InvalidConnection),
            };
            (host.to_owned(), port)
        } else {
            match hostport.rsplit_once(':') {
                Some((host, port)) => (
                    host.to_owned(),
                    Some(
                        port.parse::<u16>()
                            .map_err(|_| DbError::InvalidConnection)?,
                    ),
                ),
                None => (hostport.to_owned(), None),
            }
        };
        if !host.is_empty() {
            params.host = Some(percent_decode(&host));
        }
        if let Some(port) = port {
            params.port = Some(port);
        }
    }
    if !tail.is_empty() {
        params.dbname = Some(percent_decode(tail));
    }
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        params.apply(&percent_decode(key), percent_decode(value))?;
    }
    Ok(params)
}

fn parse_keyword_params(input: &str) -> Result<Params, DbError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(DbError::InvalidConnection);
    }
    let mut params = Params::default();
    let mut chars = trimmed.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        let mut key = String::new();
        while let Some(&ch) = chars.peek() {
            if ch == '=' || ch.is_whitespace() {
                break;
            }
            key.push(ch);
            chars.next();
        }
        while chars.peek().is_some_and(|ch| ch.is_whitespace()) {
            chars.next();
        }
        if chars.peek() != Some(&'=') {
            return Err(DbError::InvalidConnection);
        }
        chars.next();
        while chars.peek().is_some_and(|ch| ch.is_whitespace()) {
            chars.next();
        }
        let mut value = String::new();
        if chars.peek() == Some(&'\'') {
            chars.next();
            let mut closed = false;
            while let Some(ch) = chars.next() {
                match ch {
                    '\\' => {
                        if let Some(next) = chars.next() {
                            value.push(next);
                        }
                    }
                    '\'' => {
                        closed = true;
                        break;
                    }
                    other => value.push(other),
                }
            }
            if !closed {
                return Err(DbError::InvalidConnection);
            }
        } else {
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() {
                    break;
                }
                chars.next();
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        value.push(next);
                    }
                } else {
                    value.push(ch);
                }
            }
        }
        params.apply(&key, value)?;
    }
    Ok(params)
}

fn service_params(name: &str) -> Result<Params, DbError> {
    let path = env::var_os("PGSERVICEFILE")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".pg_service.conf")))
        .ok_or_else(|| DbError::msg(format!("service \"{name}\" not found")))?;
    let text = fs::read_to_string(&path).map_err(|_| {
        DbError::msg(format!(
            "service \"{name}\" not found in {}",
            path.display()
        ))
    })?;
    parse_service(&text, name).ok_or_else(|| {
        DbError::msg(format!(
            "service \"{name}\" not found in {}",
            path.display()
        ))
    })
}

fn parse_service(text: &str, name: &str) -> Option<Params> {
    let mut current: Option<String> = None;
    let mut found = false;
    let mut params = Params::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(section) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            let section = section.trim().to_owned();
            found |= section == name;
            current = Some(section);
            continue;
        }
        if current.as_deref() != Some(name) {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('\'').trim_matches('"').to_owned();
            params.apply(key, value).ok()?;
        }
    }
    found.then_some(params)
}

#[cfg(test)]
mod tests {
    use super::{
        ConnectionConfig, SslMode, parse_keyword_params, parse_service, parse_url_params,
        pgpass_password, split_pgpass_line,
    };

    #[test]
    fn parses_url_with_password_and_sslmode() {
        let config =
            ConnectionConfig::from_url("postgres://u:p@db.example:6543/app?sslmode=require")
                .expect("valid url");
        assert_eq!(config.user, "u");
        assert_eq!(config.password.as_deref(), Some("p"));
        assert_eq!(config.host, "db.example");
        assert_eq!(config.port, 6543);
        assert_eq!(config.dbname, "app");
        assert_eq!(config.sslmode, SslMode::Require);
    }

    #[test]
    fn parses_all_ssl_modes_and_rejects_unknown() {
        assert_eq!(SslMode::parse("disable").unwrap(), SslMode::Disable);
        assert_eq!(SslMode::parse("prefer").unwrap(), SslMode::Prefer);
        assert_eq!(SslMode::parse("require").unwrap(), SslMode::Require);
        assert_eq!(SslMode::parse("verify-full").unwrap(), SslMode::VerifyFull);
        assert_eq!(SslMode::parse("verifyfull").unwrap(), SslMode::VerifyFull);
        assert_eq!(SslMode::parse("VERIFY-FULL").unwrap(), SslMode::VerifyFull);
        assert!(SslMode::parse("bogus").is_err());
        assert!(ConnectionConfig::from_url("postgres://u@h/db?sslmode=bogus").is_err());
    }

    #[test]
    fn rejects_non_postgres_scheme() {
        assert!(ConnectionConfig::from_url("mysql://localhost/db").is_err());
    }

    #[test]
    fn masks_password() {
        let config = ConnectionConfig::from_url("postgres://u:secret@localhost/db").expect("url");
        let masked = config.masked();
        assert!(!masked.contains("secret"));
        assert!(masked.contains(":***@"));
    }

    #[test]
    fn parses_keyword_connection_string() {
        let config = ConnectionConfig::from_url(
            "host=db.example port=6543 user=alice password='p q' dbname=app sslmode=disable",
        )
        .expect("keyword connection string");
        assert_eq!(config.host, "db.example");
        assert_eq!(config.port, 6543);
        assert_eq!(config.user, "alice");
        assert_eq!(config.password.as_deref(), Some("p q"));
        assert_eq!(config.dbname, "app");
        assert_eq!(config.sslmode, SslMode::Disable);
    }

    #[test]
    fn keyword_parser_rejects_malformed_input() {
        assert!(parse_keyword_params("host db").is_err());
        assert!(parse_keyword_params("host='unterminated").is_err());
        assert!(parse_keyword_params("port=notaport").is_err());
    }

    #[test]
    fn service_file_section_is_parsed() {
        let text = "\
# comment
[reporting]
host = db.example
port = 6543
user = alice
dbname = reports
sslmode = require

[other]
host = other.example
";
        let params = parse_service(text, "reporting").expect("section exists");
        assert_eq!(params.host.as_deref(), Some("db.example"));
        assert_eq!(params.port, Some(6543));
        assert_eq!(params.user.as_deref(), Some("alice"));
        assert_eq!(params.dbname.as_deref(), Some("reports"));
        assert_eq!(params.sslmode, Some(SslMode::Require));
        assert!(parse_service(text, "missing").is_none());
    }

    #[test]
    fn bare_database_name_reuses_current_connection() {
        let base =
            ConnectionConfig::from_url("postgres://u:pw@db.example:6543/base").expect("base url");
        let next = ConnectionConfig::from_target("reporting", Some(&base)).expect("bare db");
        assert_eq!(next.dbname, "reporting");
        assert_eq!(next.host, "db.example");
        assert_eq!(next.port, 6543);
        assert_eq!(next.user, "u");
        assert_eq!(next.password.as_deref(), Some("pw"));
        assert!(ConnectionConfig::from_target("reporting", None).is_err());
    }

    #[test]
    fn url_query_can_override_host() {
        let params = parse_url_params("postgres://u@ignored/db?host=real&port=6543").expect("url");
        assert_eq!(params.host.as_deref(), Some("real"));
        assert_eq!(params.port, Some(6543));
    }

    #[test]
    fn url_without_path_or_authority_parses_query() {
        let config = ConnectionConfig::from_url("postgres://ada@db.example:6543?sslmode=require")
            .expect("slashless url");
        assert_eq!(config.host, "db.example");
        assert_eq!(config.port, 6543);
        assert_eq!(config.user, "ada");
        assert_eq!(config.dbname, "ada");
        assert_eq!(config.sslmode, SslMode::Require);

        let config = ConnectionConfig::from_url("postgres:///app?sslmode=disable")
            .expect("empty authority url");
        assert_eq!(config.dbname, "app");
        assert_eq!(config.sslmode, SslMode::Disable);
    }

    #[test]
    fn pgpass_permissions_reject_group_or_world_readable_files() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!(
                "pgx-pgpass-perm-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(".pgpass");
            std::fs::write(&path, "host:5432:db:user:secret\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!super::pgpass_permissions_ok(&path));
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert!(super::pgpass_permissions_ok(&path));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn pgpass_unescapes_colons_backslashes_and_skips_comments() {
        let fields = split_pgpass_line(r"db.example:5432:app:ada:p\:ss\\word").expect("5 fields");
        assert_eq!(fields[4], r"p:ss\word");
        let text = "# comment:with:colons\n\n*:5432:*:*:secret\n";
        assert_eq!(
            pgpass_password(text, "db.example", 5432, "app", "ada").as_deref(),
            Some("secret")
        );
        assert_eq!(
            pgpass_password(
                "db.example:5432:app:ada:p\\:ss",
                "db.example",
                5432,
                "app",
                "ada"
            )
            .as_deref(),
            Some("p:ss")
        );
    }

    #[test]
    fn identity_ignores_password_but_tracks_ssl_and_user() {
        let base =
            ConnectionConfig::from_url("postgres://ada:secret@db.example:5432/app?sslmode=require")
                .unwrap();
        let other_password =
            ConnectionConfig::from_url("postgres://ada:other@db.example:5432/app?sslmode=require")
                .unwrap();
        let other_ssl =
            ConnectionConfig::from_url("postgres://ada:secret@db.example:5432/app?sslmode=disable")
                .unwrap();
        let other_user =
            ConnectionConfig::from_url("postgres://bob:secret@db.example:5432/app?sslmode=require")
                .unwrap();
        assert_eq!(base.identity(), other_password.identity());
        assert_eq!(base.identity(), "ada@db.example:5432/app?sslmode=require");
        assert_ne!(base.identity(), other_ssl.identity());
        assert_ne!(base.identity(), other_user.identity());
        assert!(!base.identity().contains("secret"));
    }

    #[test]
    fn tokio_config_honors_ssl_mode() {
        use tokio_postgres::config::SslMode as TokioSslMode;
        let disable = ConnectionConfig::from_url("postgres://u@h/db?sslmode=disable")
            .unwrap()
            .to_tokio_config();
        assert_eq!(disable.get_ssl_mode(), TokioSslMode::Disable);
        let prefer = ConnectionConfig::from_url("postgres://u@h/db?sslmode=prefer")
            .unwrap()
            .to_tokio_config();
        assert_eq!(prefer.get_ssl_mode(), TokioSslMode::Prefer);
        let require = ConnectionConfig::from_url("postgres://u@h/db?sslmode=require")
            .unwrap()
            .to_tokio_config();
        assert_eq!(require.get_ssl_mode(), TokioSslMode::Require);
        let verify = ConnectionConfig::from_url("postgres://u@h/db?sslmode=verify-full")
            .unwrap()
            .to_tokio_config();
        assert_eq!(verify.get_ssl_mode(), TokioSslMode::Require);
    }
}
