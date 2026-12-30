use crate::error::{OrmError, OrmResult};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::statements::{Counters, StatementCache};
use std::fmt;
#[cfg(feature = "sync")]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
#[cfg(any(feature = "sync", feature = "async"))]
use std::sync::Arc;
use std::time::Duration;
#[cfg(any(feature = "sync", feature = "async"))]
use tokio_postgres::NoTls;

/// Whether connections are encrypted.
///
/// There is deliberately no "prefer" mode: a connection is either verified or
/// explicitly plaintext, never silently downgraded.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub enum TlsMode {
    /// Plaintext. For local development and trusted sockets only.
    #[default]
    Disable,
    /// TLS with full certificate chain and hostname verification.
    #[cfg(feature = "tls-rustls")]
    Require(crate::tls::TlsConfig),
}

/// Database connection configuration.
///
/// Supports parsing EF-style connection strings:
/// ```text
/// Server=localhost;Port=5432;Database=mydb;Username=postgres;Password=secret
/// ```
///
/// Keys (case-insensitive):
/// - `Server` / `Host`, `Port`, `Database` / `Db`
/// - `Username` / `User` / `Uid`, `Password` / `Pwd`
/// - `SslMode`: `Disable`, or `Require` / `VerifyFull` (both verify fully)
/// - `RootCertificate`: path to a PEM bundle that replaces the system roots
/// - `Timeout`: connect timeout in seconds
///
/// A value containing `;` or surrounding spaces is written in single or double
/// quotes, doubling the quote character inside: `Password="a;b""c"`.
/// Other keys are ignored, except misspelled TLS keys, which are errors. `Debug` and `Display` never show the password.
#[derive(Clone)]
pub struct DbConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    password: String,
    tls: TlsMode,
    connect_timeout: Duration,
    network_timeout: Duration,
    statement_timeout: Option<Duration>,
    lock_timeout: Option<Duration>,
    statement_cache: usize,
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
            tls: TlsMode::Disable,
            connect_timeout: Duration::from_secs(10),
            network_timeout: Duration::from_secs(60),
            statement_timeout: None,
            lock_timeout: None,
            statement_cache: crate::statements::DEFAULT_CAPACITY,
        }
    }

    /// Choose the transport security. The default is plaintext.
    pub fn tls(mut self, tls: TlsMode) -> Self {
        self.tls = tls;
        self
    }

    /// Limit how long establishing one connection may take (default 10 s).
    ///
    /// It covers name resolution, TCP, TLS and authentication. The blocking driver cannot
    /// interrupt an attempt, so an abandoned one ends in a background thread, at most 32
    /// of them per pool.
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Notice within roughly this time that the server's host is gone (default 60 s,
    /// at least 5 s).
    ///
    /// This sets TCP keepalives and, on Linux, the limit for unacknowledged data; a pending
    /// call then fails with a connection error. The operating system does the timing: Windows
    /// can take about twice as long. It is **not** a limit on a query: a host that is
    /// reachable but does not answer never triggers it.
    pub fn network_timeout(mut self, timeout: Duration) -> Self {
        self.network_timeout = timeout;
        self
    }

    /// Let the server cancel every statement of these sessions that runs longer (default:
    /// no limit). A transaction can override it with `TransactionOptions`.
    ///
    /// This and `lock_timeout` are sent as startup options, which some poolers reject.
    pub fn statement_timeout(mut self, timeout: Duration) -> Self {
        self.statement_timeout = Some(timeout);
        self
    }

    /// Let the server cancel every statement that waits longer for a lock (default: no limit).
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = Some(timeout);
        self
    }

    /// How many prepared statements each connection keeps (default 128); 0 turns the cache off.
    ///
    /// The least recently used one is closed first. Each also takes memory on the server.
    pub fn statement_cache(mut self, capacity: usize) -> Self {
        self.statement_cache = capacity;
        self
    }

    /// The plaintext password. Named so that call sites are easy to audit.
    pub fn expose_password(&self) -> &str {
        &self.password
    }

    /// Parse an EF-style connection string.
    ///
    /// # Example
    /// ```
    /// use rustorm::config::DbConfig;
    /// let config = DbConfig::from_connection_string(
    ///     "Server=localhost;Port=5432;Database=mydb;Username=postgres;Password='a;b'"
    /// ).unwrap();
    /// assert_eq!(config.host, "localhost");
    /// assert_eq!(config.expose_password(), "a;b");
    /// assert!(!format!("{config:?}").contains("a;b"));
    /// ```
    pub fn from_connection_string(conn_str: &str) -> OrmResult<Self> {
        let mut config = DbConfig::new("localhost", 5432, "", "", "");
        let mut ssl_mode = None;
        let mut root_certificate = None;

        for (key, value) in parse_pairs(conn_str)? {
            match key.as_str() {
                "server" | "host" => config.host = value,
                "port" => {
                    config.port = value.parse().map_err(|_| {
                        OrmError::Config("Port must be a number from 1 to 65535".into())
                    })?
                }
                "database" | "db" => config.database = value,
                "username" | "user" | "uid" => config.username = value,
                "password" | "pwd" => config.password = value,
                "sslmode" | "ssl mode" => ssl_mode = Some(value.to_ascii_lowercase()),
                "rootcertificate" | "root certificate" => root_certificate = Some(value),
                "timeout" => {
                    let secs: u64 = value.parse().map_err(|_| {
                        OrmError::Config("Timeout must be a whole number of seconds".into())
                    })?;
                    config.connect_timeout = Duration::from_secs(secs);
                }
                // A misspelled TLS key must not end in a plaintext connection.
                k if ["ssl", "tls", "cert"].iter().any(|word| k.contains(word)) => {
                    return Err(OrmError::Config(
                        "unsupported TLS key in the connection string; use SslMode and RootCertificate"
                            .into(),
                    ));
                }
                _ => {} // ADO.NET strings carry keys that do not apply here
            }
        }
        config.tls = match ssl_mode.as_deref() {
            Some("require" | "verifyfull" | "verify-full") => {
                verified_tls(root_certificate.as_deref())?
            }
            Some("disable") => TlsMode::Disable,
            None if root_certificate.is_none() => TlsMode::Disable,
            _ => {
                return Err(OrmError::Config(
                    "SslMode must be Disable, Require or VerifyFull; RootCertificate needs a \
                     verifying mode"
                        .into(),
                ))
            }
        };
        config.validate()?;
        Ok(config)
    }

    pub(crate) fn validate(&self) -> OrmResult<()> {
        let problem = if self.database.is_empty() {
            "Database name is required"
        } else if self.host.is_empty() {
            "Host is required"
        } else if self.port == 0 {
            "Port must be a number from 1 to 65535"
        } else if self.connect_timeout.is_zero() {
            "Connect timeout must be greater than zero"
        } else if self.network_timeout < Duration::from_secs(5) {
            "Network timeout must be at least 5 seconds"
        } else if [self.statement_timeout, self.lock_timeout]
            .iter()
            .any(|t| t.is_some_and(|t| t.is_zero()))
        {
            "Statement and lock timeouts must be greater than zero"
        } else if [&self.host, &self.database, &self.username, &self.password]
            .iter()
            .any(|v| v.contains('\0'))
        {
            "Connection settings must not contain NUL characters"
        } else {
            return Ok(());
        };
        Err(OrmError::Config(problem.into()))
    }

    /// Convert to a PostgreSQL `libpq` connection string.
    ///
    /// The result contains the plaintext password: never log it. Rustorm itself
    /// connects through structured configuration and does not use this string.
    pub fn to_postgres_string(&self) -> String {
        let quote = |v: &str| format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'"));
        let mut out = format!(
            "host={} port={} dbname={} user={} password={}",
            quote(&self.host),
            self.port,
            quote(&self.database),
            quote(&self.username),
            quote(&self.password)
        );
        if self.requires_tls() {
            out.push_str(" sslmode=require");
        }
        out
    }

    fn requires_tls(&self) -> bool {
        !matches!(self.tls, TlsMode::Disable)
    }

    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn target(&self) -> OrmResult<Target> {
        use tokio_postgres::config::SslMode;
        self.validate()?;
        // "[::1]" is how IPv6 hosts are written next to a port; the driver wants the bare address.
        let host = self
            .host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(&self.host);
        let mut pg = tokio_postgres::Config::new();
        pg.host(host)
            .port(self.port)
            .dbname(&self.database)
            .password(&self.password)
            .connect_timeout(self.connect_timeout)
            // Keepalives find a dead peer while waiting for a reply, the user timeout while
            // sending. Together about: 1/2 idle + 3 probes, 1/6 apart.
            .keepalives(true)
            .keepalives_idle(self.network_timeout / 2)
            .keepalives_interval((self.network_timeout / 6).max(Duration::from_secs(1)))
            .keepalives_retries(3)
            .tcp_user_timeout(self.network_timeout)
            .ssl_mode(if self.requires_tls() {
                SslMode::Require
            } else {
                SslMode::Disable
            });
        if !self.username.is_empty() {
            pg.user(&self.username);
        }
        let mut options = Vec::new();
        for (name, value) in [
            ("statement_timeout", self.statement_timeout),
            ("lock_timeout", self.lock_timeout),
        ] {
            if let Some(timeout) = value {
                let ms = crate::transaction::timeout_ms(timeout)?;
                options.push(format!("-c {name}={ms}"));
            }
        }
        if !options.is_empty() {
            // Startup options become the session's defaults, so RESET ALL returns to them.
            pg.options(options.join(" "));
        }
        let connector = match &self.tls {
            TlsMode::Disable => Connector::Plain,
            #[cfg(feature = "tls-rustls")]
            TlsMode::Require(tls) => Connector::Rustls(tls.connector()?),
        };
        Ok(Target {
            pg,
            connector,
            connect_timeout: Some(self.connect_timeout),
            statement_cache: self.statement_cache,
            counters: Arc::default(),
            #[cfg(feature = "sync")]
            abandoned: Arc::default(),
        })
    }
}

/// Everything needed to open connections, resolved once per pool or context.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) struct Target {
    pub pg: tokio_postgres::Config,
    pub connector: Connector,
    /// `None` only for a raw connection string without one.
    pub connect_timeout: Option<Duration>,
    pub statement_cache: usize,
    pub counters: Arc<Counters>,
    /// Blocking connection attempts that outlived their timeout.
    #[cfg(feature = "sync")]
    pub abandoned: Arc<AtomicUsize>,
}

#[cfg(feature = "tls-rustls")]
fn verified_tls(root_certificate: Option<&str>) -> OrmResult<TlsMode> {
    use crate::tls::TlsConfig;
    Ok(TlsMode::Require(match root_certificate {
        Some(path) => TlsConfig::with_ca_file(path)?,
        None => TlsConfig::system_roots()?,
    }))
}

#[cfg(not(feature = "tls-rustls"))]
fn verified_tls(_: Option<&str>) -> OrmResult<TlsMode> {
    Err(OrmError::Config(
        "SslMode requires TLS, but rustorm was built without the `tls-rustls` feature".into(),
    ))
}

/// How to secure a socket, resolved once per pool or context.
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Clone)]
pub(crate) enum Connector {
    Plain,
    #[cfg(feature = "tls-rustls")]
    Rustls(tokio_postgres_rustls::MakeRustlsConnect),
}

#[cfg(feature = "sync")]
impl Connector {
    fn connect_sync(&self, pg: tokio_postgres::Config) -> Result<postgres::Client, OrmError> {
        let pg = postgres::Config::from(pg);
        Ok(match self {
            Connector::Plain => pg.connect(NoTls)?,
            #[cfg(feature = "tls-rustls")]
            Connector::Rustls(tls) => pg.connect(tls.clone())?,
        })
    }
}

#[cfg(feature = "sync")]
impl Target {
    /// Connect within the timeout.
    ///
    /// The blocking driver limits only the TCP connect: a server that accepts and then stays
    /// silent would block forever. So the attempt runs in a thread that can be left behind.
    pub(crate) fn connect_sync(&self) -> OrmResult<crate::driver::BlockingClient> {
        const MAX_ABANDONED: usize = 32;
        let inner = match self.connect_timeout {
            None => self.connector.connect_sync(self.pg.clone())?,
            Some(_) if self.abandoned.load(SeqCst) >= MAX_ABANDONED => {
                return Err(OrmError::ConnectTimeout)
            }
            Some(timeout) => {
                let (pg, connector) = (self.pg.clone(), self.connector.clone());
                let abandoned = Arc::clone(&self.abandoned);
                // Set by whichever side is first: the thread when done, the caller when it
                // gives up. The second one adjusts the counter, so it changes in pairs.
                let ended = Arc::new(AtomicBool::new(false));
                let thread_ended = Arc::clone(&ended);
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::Builder::new()
                    .name("rustorm-connect".into())
                    .spawn(move || {
                        // If nobody waits any more, the client is dropped, which closes it.
                        let _ = sender.send(connector.connect_sync(pg));
                        if thread_ended.swap(true, SeqCst) {
                            abandoned.fetch_sub(1, SeqCst);
                        }
                    })
                    .map_err(|e| OrmError::Unknown(format!("cannot start a thread: {e}")))?;
                use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
                match receiver.recv_timeout(timeout) {
                    Ok(client) => client?,
                    Err(Disconnected) => {
                        return Err(OrmError::Unknown("the connection attempt panicked".into()))
                    }
                    Err(Timeout) => {
                        // Counted first, so the thread never subtracts from zero.
                        self.abandoned.fetch_add(1, SeqCst);
                        if ended.swap(true, SeqCst) {
                            self.abandoned.fetch_sub(1, SeqCst);
                        }
                        return Err(OrmError::ConnectTimeout);
                    }
                }
            }
        };
        Ok(crate::driver::BlockingClient {
            inner,
            statements: StatementCache::new(self.statement_cache, Arc::clone(&self.counters)),
        })
    }
}

#[cfg(feature = "async")]
impl Target {
    /// Connect and drive the connection on `tasks`. The driver task ends by
    /// itself when the returned client is dropped.
    pub(crate) async fn connect_async(
        &self,
        tasks: &tokio_util::task::TaskTracker,
    ) -> OrmResult<crate::driver::AsyncClient> {
        let pg = &self.pg;
        let connect = async {
            Ok::<_, OrmError>(match &self.connector {
                Connector::Plain => {
                    let (client, connection) = pg.connect(NoTls).await?;
                    tasks.spawn(connection);
                    client
                }
                #[cfg(feature = "tls-rustls")]
                Connector::Rustls(tls) => {
                    let (client, connection) = pg.connect(tls.clone()).await?;
                    tasks.spawn(connection);
                    client
                }
            })
        };
        let inner = match self.connect_timeout {
            Some(timeout) => tokio::time::timeout(timeout, connect)
                .await
                .map_err(|_| OrmError::ConnectTimeout)??,
            None => connect.await?,
        };
        Ok(crate::driver::AsyncClient {
            inner,
            statements: StatementCache::new(self.statement_cache, Arc::clone(&self.counters)),
            connector: self.connector.clone(),
            in_flight: false,
        })
    }
}

/// Split `key=value;...`. Errors never echo the input: it may hold a password.
fn parse_pairs(input: &str) -> OrmResult<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    let mut rest = input.trim_start();
    while !rest.is_empty() {
        if let Some(next) = rest.strip_prefix(';') {
            rest = next.trim_start();
            continue;
        }
        let position = pairs.len() + 1;
        let bad =
            |what: &str| OrmError::Config(format!("connection string setting #{position}: {what}"));
        let (key, value) = rest
            .split_once('=')
            .filter(|(key, _)| !key.contains(';'))
            .ok_or_else(|| bad("expected Key=Value"))?;
        let value = value.trim_start();
        let parsed;
        match value.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let mut out = String::new();
                let mut chars = value[1..].char_indices().peekable();
                let end = loop {
                    match chars.next().ok_or_else(|| bad("unterminated quote"))? {
                        (_, c) if c == quote && chars.peek().is_some_and(|(_, n)| *n == quote) => {
                            chars.next();
                            out.push(quote);
                        }
                        (i, c) if c == quote => break i + 2,
                        (_, c) => out.push(c),
                    }
                };
                parsed = out;
                rest = value[end..].trim_start();
                if !rest.is_empty() && !rest.starts_with(';') {
                    return Err(bad("unexpected text after the closing quote"));
                }
            }
            _ => {
                let end = value.find(';').unwrap_or(value.len());
                parsed = value[..end].trim_end().to_string();
                rest = &value[end..];
            }
        }
        pairs.push((key.trim().to_lowercase(), parsed));
    }
    Ok(pairs)
}

impl fmt::Display for DbConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "host={} port={} dbname={} user={}",
            self.host, self.port, self.database, self.username
        )
    }
}

impl fmt::Debug for DbConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("tls", &self.tls)
            .field("connect_timeout", &self.connect_timeout)
            .field("network_timeout", &self.network_timeout)
            .field("statement_timeout", &self.statement_timeout)
            .field("lock_timeout", &self.lock_timeout)
            .field("statement_cache", &self.statement_cache)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn password(conn: &str) -> String {
        DbConfig::from_connection_string(&format!("Database=d;{conn}"))
            .unwrap()
            .password
    }

    #[test]
    fn values_with_special_characters_survive() {
        assert_eq!(password("Password=p=a ss"), "p=a ss");
        assert_eq!(password("Password='a;b=c'"), "a;b=c");
        assert_eq!(password("Password=\"a;\"\"b\";Port=1"), "a;\"b");
        assert_eq!(password("Password=' x '"), " x ");
        assert_eq!(password("Password=пароль🔑"), "пароль🔑");
        assert_eq!(password("Password=a%20b"), "a%20b");
        assert_eq!(password(r"Password=a\b'c"), r"a\b'c");
        assert_eq!(password("Password="), "");
    }

    #[test]
    fn libpq_string_round_trips_through_the_driver_parser() {
        for secret in ["it's", r"back\slash", "sp ace", "a=b;c", "", "юникод"] {
            let config = DbConfig::new("::1", 5433, "my db", "u ser", secret);
            let parsed: tokio_postgres::Config = config.to_postgres_string().parse().unwrap();
            assert_eq!(parsed.get_password().unwrap_or_default(), secret.as_bytes());
            assert_eq!(parsed.get_dbname(), Some("my db"));
            assert_eq!(parsed.get_user(), Some("u ser"));
        }
    }

    #[test]
    fn bad_input_is_rejected_without_leaking() {
        for bad in [
            "Database=d;Password=hun;ter2",
            "Database=d;Password='hunter2",
            "Database=d;Password='hunter2'x",
            "Database=d;Port=hunter2",
            "Password=hunter2",
            "Database=d;Password=hunter2;SslMode=Prefer",
            "Database=d;Password=hunter2;Port=0",
            "Database=d;Password=hunter2;RootCertificate=x.pem",
            "Database=d;Password=hunter2;Timeout=0",
            "Database=d;Password=hunter2;SslMod=VerifyFull",
        ] {
            let error = DbConfig::from_connection_string(bad).unwrap_err();
            let text = format!("{error} {error:?}");
            assert!(!text.contains("hun") && !text.contains("ter2"), "{text}");
        }
    }

    #[test]
    fn formatting_redacts_the_password() {
        let config = DbConfig::new("h", 1, "d", "u", "hunter2");
        assert!(!format!("{config:?} {config}").contains("hunter2"));
    }
}
