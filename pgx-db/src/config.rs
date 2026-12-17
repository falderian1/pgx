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
    /// psql-like defaults from `PG*` env vars.
    pub fn from_env() -> Self {
        Self::from_parts(Params::default()).unwrap_or_else(|_| {
            let user = env::var("PGUSER")
                .or_else(|_| env::var("USER"))
                .unwrap_or_else(|_| "postgres".into());
            let dbname = env::var("PGDATABASE").unwrap_or_else(|_| user.clone());
            let sslmode = env::var("PGSSLMODE")
                .ok()
                .and_then(|value| SslMode::parse(&value).ok())
                .unwrap_or(SslMode::Prefer);
            let mut config = Self {
                host: env::var("PGHOST").unwrap_or_else(|_| "localhost".into()),
                port: env::var("PGPORT")
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(5432),
                user,
                password: env::var("PGPASSWORD").ok(),
                dbname,
                sslmode,
            };
            config.load_pgpass();
            config
        })
    }

    /// Parse a URL (`postgres://...`) or libpq keyword string
    /// (`host=... user=... dbname=...`), honoring `service=` / `PGSERVICE`.
    pub fn from_url(url: &str) -> Result<Self, DbError> {
        let trimmed = url.trim();
        if trimmed.starts_with("postgres://") || trimmed.starts_with("postgresql://") {
            let params = parse_url_params(trimmed)?;
            if params.host.is_none() && params.service.is_none() {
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
            None => env_nonempty("PGSSLMODE")
                .and_then(|value| SslMode::parse(&value).ok())
                .unwrap_or(SslMode::Prefer),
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
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        for line in text.lines() {
            let fields: Vec<&str> = line.splitn(5, ':').collect();
            if fields.len() != 5 {
                continue;
            }
            if matches_field(fields[0], &self.host)
                && matches_field(fields[1], &self.port.to_string())
                && matches_field(fields[2], &self.dbname)
                && matches_field(fields[3], &self.user)
            {
                self.password = Some(fields[4].to_owned());
                return;
            }
        }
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

    pub fn to_tokio_config(&self) -> tokio_postgres::Config {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&self.host)
            .port(self.port)
            .user(&self.user)
            .dbname(&self.dbname);
        if let Some(password) = &self.password {
            config.password(password);
        }
        config
    }
}

fn pgpass_path() -> Option<PathBuf> {
    env::var_os("PGPASSFILE")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".pgpass")))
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
    let (authority, tail) = rest.split_once('/').unwrap_or((rest, ""));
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
    let (dbpart, query) = tail.split_once('?').unwrap_or((tail, ""));
    if !dbpart.is_empty() {
        params.dbname = Some(percent_decode(dbpart));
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
    use super::{ConnectionConfig, SslMode, parse_keyword_params, parse_service, parse_url_params};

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
}
