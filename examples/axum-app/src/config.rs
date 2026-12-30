//! Settings from the environment. Nothing here is printed: `DbConfig` hides the password, and
//! errors name the variable, not its value.
use rustorm::prelude::*;
use std::sync::Arc;
use std::time::Duration;

fn var(name: &str) -> OrmResult<String> {
    std::env::var(name).map_err(|_| OrmError::Config(format!("{name} is not set")))
}

pub fn database() -> OrmResult<DbConfig> {
    let port = match std::env::var("APP_DB_PORT") {
        Ok(port) => port
            .parse()
            .map_err(|_| OrmError::Config("APP_DB_PORT is not a port".into()))?,
        Err(_) => 5432,
    };
    // Verified TLS unless someone asks for the opposite by name.
    let tls = match std::env::var("APP_DB_TLS").as_deref() {
        Ok("disable") => TlsMode::Disable,
        Ok(_) => return Err(OrmError::Config("APP_DB_TLS can only be `disable`".into())),
        Err(_) => TlsMode::Require(match std::env::var("APP_DB_CA_FILE") {
            Ok(path) => TlsConfig::with_ca_file(&path)?,
            Err(_) => TlsConfig::system_roots()?,
        }),
    };
    Ok(DbConfig::new(
        &var("APP_DB_HOST")?,
        port,
        &var("APP_DB_NAME")?,
        &var("APP_DB_USER")?,
        &var("APP_DB_PASSWORD")?,
    )
    .tls(tls)
    .connect_timeout(Duration::from_secs(5))
    // The server stops what takes too long, even if this process is gone.
    .statement_timeout(Duration::from_secs(10))
    .lock_timeout(Duration::from_secs(3)))
}

pub async fn pool(config: DbConfig) -> OrmResult<AsyncConnectionPool> {
    AsyncConnectionPool::builder()
        // Instances × max_connections must stay below the server's limit.
        .max_connections(16)
        .min_connections(2)
        .acquire_timeout(Duration::from_secs(3))
        .interceptor(Arc::new(TracingInterceptor {
            slow_threshold: Duration::from_millis(250),
        }))
        .build(config)
        .await
}
