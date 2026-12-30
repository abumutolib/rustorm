use rustorm::prelude::*;

/// The examples drop and create tables, so they only accept a database made for them:
///
/// ```sh
/// createdb rustorm_example
/// export RUSTORM_EXAMPLE_DB="Host=localhost;Database=rustorm_example;Username=me;Password=..."
/// ```
pub fn config() -> OrmResult<DbConfig> {
    let url = std::env::var("RUSTORM_EXAMPLE_DB").map_err(|_| {
        OrmError::Config("set RUSTORM_EXAMPLE_DB, see examples/common/mod.rs".into())
    })?;
    let config = DbConfig::from_connection_string(&url)?;
    if !config.database.starts_with("rustorm_") {
        return Err(OrmError::Config(
            "the example database name must start with `rustorm_`".into(),
        ));
    }
    Ok(config)
}
