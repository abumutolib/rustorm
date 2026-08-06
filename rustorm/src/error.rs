use thiserror::Error;

#[derive(Error, Debug)]
pub enum OrmError {
    #[error("Database error: {0}")]
    Postgres(#[from] postgres::Error),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Entity not found: {0}")]
    NotFound(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Migration error: {0}")]
    Migration(String),

    #[error("Concurrency conflict: {0}")]
    Concurrency(String),

    #[error("Unknown error: {0}")]
    Unknown(String),
}

pub type OrmResult<T> = Result<T, OrmError>;
