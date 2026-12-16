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
    }

    pub fn from_url(url: &str) -> Result<Self, DbError> {
        let rest = url
            .strip_prefix("postgres://")
            .or_else(|| url.strip_prefix("postgresql://"))
            .ok_or(DbError::InvalidConnection)?;
        let (authority, tail) = rest.split_once('/').unwrap_or((rest, ""));
        let (userinfo, hostport) = authority
            .rsplit_once('@')
            .map(|(user, host)| (Some(user), host))
            .unwrap_or((None, authority));

        let (user, password) = match userinfo {
            Some(info) => match info.split_once(':') {
                Some((user, password)) => (user.to_owned(), Some(password.to_owned())),
                None => (info.to_owned(), None),
            },
            None => (
                env::var("PGUSER")
                    .or_else(|_| env::var("USER"))
                    .unwrap_or_else(|_| "postgres".into()),
                None,
            ),
        };

        let (host, port) = match hostport.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() => (
                host.to_owned(),
                port.parse::<u16>()
                    .map_err(|_| DbError::InvalidConnection)?,
            ),
            _ => (hostport.to_owned(), 5432),
        };

        let mut dbname = tail.split('?').next().unwrap_or("").to_owned();
        if dbname.is_empty() {
            dbname = user.clone();
        }
        let mut sslmode = SslMode::Prefer;
        for pair in tail.split('?').nth(1).unwrap_or("").split('&') {
            if let Some((key, value)) = pair.split_once('=')
                && key == "sslmode"
            {
                sslmode = SslMode::parse(value)?;
            }
        }

        Ok(Self {
            host,
            port,
            user,
            password,
            dbname,
            sslmode,
        })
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

#[cfg(test)]
mod tests {
    use super::{ConnectionConfig, SslMode};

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
}
