use crate::error::{OrmError, OrmResult};

/// Database connection configuration.
///
/// Supports parsing EF-style connection strings:
/// ```text
/// Server=localhost;Port=5432;Database=mydb;Username=postgres;Password=secret
/// ```
///
/// Key aliases supported:
/// - Server / Host
/// - Port
/// - Database / Db
/// - Username / User / Uid
/// - Password / Pwd
#[derive(Debug, Clone)]
pub struct DbConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
}

impl DbConfig {
    /// Create a new DbConfig with explicit values.
    pub fn new(host: &str, port: u16, database: &str, username: &str, password: &str) -> Self {
        DbConfig {
            host: host.to_string(),
            port,
            database: database.to_string(),
            username: username.to_string(),
            password: password.to_string(),
        }
    }

    /// Parse an EF-style connection string.
    ///
    /// Format: `Key=Value;Key=Value;...`
    ///
    /// # Example
    /// ```
    /// use rustorm::config::DbConfig;
    /// let config = DbConfig::from_connection_string(
    ///     "Server=localhost;Port=5432;Database=mydb;Username=postgres;Password=secret"
    /// ).unwrap();
    /// assert_eq!(config.host, "localhost");
    /// assert_eq!(config.database, "mydb");
    /// ```
    pub fn from_connection_string(conn_str: &str) -> OrmResult<Self> {
        let mut host = String::from("localhost");
        let mut port: u16 = 5432;
        let mut database = String::new();
        let mut username = String::new();
        let mut password = String::new();

        for part in conn_str.split(';') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }

            let (key, value) = part.split_once('=').ok_or_else(|| {
                OrmError::Config(format!("Invalid connection string segment: '{}'", part))
            })?;

            match key.trim().to_lowercase().as_str() {
                "server" | "host" => host = value.trim().to_string(),
                "port" => {
                    port = value.trim().parse().map_err(|_| {
                        OrmError::Config(format!("Invalid port value: '{}'", value.trim()))
                    })?;
                }
                "database" | "db" => database = value.trim().to_string(),
                "username" | "user" | "uid" => username = value.trim().to_string(),
                "password" | "pwd" => password = value.trim().to_string(),
                _ => {} // ignore unknown keys
            }
        }

        if database.is_empty() {
            return Err(OrmError::Config("Database name is required".to_string()));
        }

        Ok(DbConfig {
            host,
            port,
            database,
            username,
            password,
        })
    }

    /// Convert to a PostgreSQL `libpq` connection string.
    pub fn to_postgres_string(&self) -> String {
        format!(
            "host={} port={} dbname={} user={} password={}",
            self.host, self.port, self.database, self.username, self.password
        )
    }
}

impl std::fmt::Display for DbConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "host={} port={} dbname={} user={}",
            self.host, self.port, self.database, self.username
        )
    }
}
