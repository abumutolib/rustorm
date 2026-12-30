use std::fmt;
use thiserror::Error;
use tokio_postgres::error::SqlState;

/// Errors returned by every Rustorm operation.
///
/// `Display` and `Debug` never include server messages, `DETAIL` text or
/// parameter values, because PostgreSQL echoes row data there. The complete
/// driver error stays available through [`OrmError::db_error`] and
/// [`std::error::Error::source`]; reporters that print the whole source chain
/// will therefore print it too.
#[derive(Error)]
#[non_exhaustive]
pub enum OrmError {
    #[error("Database error: {}", describe(.0))]
    Postgres(#[from] tokio_postgres::Error),
    #[error("Configuration error: {0}")]
    Config(String),
    #[error("TLS error: {0}")]
    Tls(String),
    #[error("Timed out connecting to the database")]
    ConnectTimeout,
    #[error("Timed out waiting for a pooled connection")]
    PoolTimeout,
    #[error("Connection pool is closed")]
    PoolClosed,
    #[error("Entity not found: {0}")]
    NotFound(String),
    #[error("Validation error: {0}")]
    Validation(String),
    /// A row did not match the entity: missing column, wrong type or unexpected NULL.
    #[error("Cannot decode column \"{column}\" of {entity}")]
    Decode {
        entity: &'static str,
        column: &'static str,
        #[source]
        source: tokio_postgres::Error,
    },
    #[error("Migration error: {0}")]
    Migration(String),
    /// Nothing was migrated; the other runner is still working.
    #[error("Timed out waiting for another migration runner")]
    MigrationLockTimeout,
    #[error("Concurrency conflict: {0}")]
    Concurrency(String),
    /// A statement failed earlier, so PostgreSQL rolled the transaction back
    /// instead of committing it. Nothing was persisted.
    #[error("Transaction was rolled back because an earlier statement in it failed")]
    TransactionAborted,
    /// The connection failed while `COMMIT` was in progress. The transaction may
    /// or may not have been committed; never retry it blindly.
    #[error("Commit outcome is unknown: {}", describe_opt(.0))]
    UnknownCommitOutcome(#[source] Option<tokio_postgres::Error>),
    #[error("Unknown error: {0}")]
    Unknown(String),
}

pub type OrmResult<T> = Result<T, OrmError>;

/// Coarse classification of an [`OrmError`], derived from SQLSTATE where there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    Configuration,
    Connection,
    Authentication,
    Tls,
    /// The server refused the connection because it has no free slots.
    TooManyConnections,
    PoolTimeout,
    PoolClosed,
    /// SQLSTATE 57014: `statement_timeout` expired or the query was cancelled.
    /// PostgreSQL uses one code for both.
    QueryCanceled,
    /// SQLSTATE 55P03: `lock_timeout` expired or `NOWAIT` found the row locked.
    LockNotAvailable,
    Deadlock,
    SerializationFailure,
    ConcurrencyConflict,
    UniqueViolation,
    ForeignKeyViolation,
    NotNullViolation,
    CheckViolation,
    TransactionAborted,
    UnknownCommitOutcome,
    Migration,
    Decode,
    Validation,
    NotFound,
    Query,
    Other,
}

impl OrmError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            OrmError::Postgres(e) => postgres_kind(e),
            OrmError::Config(_) => ErrorKind::Configuration,
            OrmError::Tls(_) => ErrorKind::Tls,
            OrmError::ConnectTimeout => ErrorKind::Connection,
            OrmError::PoolTimeout => ErrorKind::PoolTimeout,
            OrmError::PoolClosed => ErrorKind::PoolClosed,
            OrmError::NotFound(_) => ErrorKind::NotFound,
            OrmError::Validation(_) => ErrorKind::Validation,
            OrmError::Decode { .. } => ErrorKind::Decode,
            OrmError::Migration(_) => ErrorKind::Migration,
            OrmError::MigrationLockTimeout => ErrorKind::LockNotAvailable,
            OrmError::Concurrency(_) => ErrorKind::ConcurrencyConflict,
            OrmError::TransactionAborted => ErrorKind::TransactionAborted,
            OrmError::UnknownCommitOutcome(_) => ErrorKind::UnknownCommitOutcome,
            OrmError::Unknown(_) => ErrorKind::Other,
        }
    }

    /// The structured server error, including message, detail and constraint.
    /// May contain row data; do not log it unredacted.
    pub fn db_error(&self) -> Option<&tokio_postgres::error::DbError> {
        match self {
            OrmError::Postgres(e) | OrmError::UnknownCommitOutcome(Some(e)) => e.as_db_error(),
            _ => None,
        }
    }

    /// The five-character SQLSTATE, when the server reported one.
    pub fn sqlstate(&self) -> Option<&str> {
        self.db_error().map(|e| e.code().code())
    }

    /// The condition may go away by itself. This does **not** mean the operation
    /// is safe to repeat; see [`OrmError::is_retryable_transaction`].
    pub fn is_transient(&self) -> bool {
        self.is_connection_error()
            || matches!(
                self.kind(),
                ErrorKind::Deadlock
                    | ErrorKind::SerializationFailure
                    | ErrorKind::LockNotAvailable
                    | ErrorKind::QueryCanceled
                    | ErrorKind::PoolTimeout
                    | ErrorKind::TooManyConnections
            )
    }

    /// The server guarantees the whole transaction was rolled back and running it again can
    /// succeed: a serialization failure, a deadlock, or a cached statement that a schema
    /// change made outdated.
    pub fn is_retryable_transaction(&self) -> bool {
        matches!(
            self.kind(),
            ErrorKind::Deadlock | ErrorKind::SerializationFailure
        ) || matches!(self, OrmError::Postgres(e) if crate::statements::is_stale(e))
    }

    pub fn is_connection_error(&self) -> bool {
        self.kind() == ErrorKind::Connection
    }

    pub fn is_constraint_violation(&self) -> bool {
        self.sqlstate().is_some_and(|c| c.starts_with("23"))
    }

    pub fn is_concurrency_conflict(&self) -> bool {
        matches!(
            self.kind(),
            ErrorKind::ConcurrencyConflict | ErrorKind::SerializationFailure
        )
    }

    pub fn is_timeout(&self) -> bool {
        matches!(self, OrmError::ConnectTimeout)
            || matches!(
                self.kind(),
                ErrorKind::PoolTimeout | ErrorKind::LockNotAvailable | ErrorKind::QueryCanceled
            )
    }

    /// Classify a failed top-level `COMMIT`.
    pub(crate) fn from_commit(e: tokio_postgres::Error) -> Self {
        match e.code() {
            Some(c) if *c == SqlState::IN_FAILED_SQL_TRANSACTION => OrmError::TransactionAborted,
            // The session was killed around the commit: the record may be durable.
            Some(c) if !is_session_loss(c) => OrmError::Postgres(e),
            _ => OrmError::UnknownCommitOutcome(Some(e)),
        }
    }
}

fn is_session_loss(c: &SqlState) -> bool {
    c.code().starts_with("08") || c.code().starts_with("57P")
}

fn postgres_kind(e: &tokio_postgres::Error) -> ErrorKind {
    let Some(code) = e.code() else {
        // No SQLSTATE: the failure happened on the client side of the wire.
        // The driver has no accessor for its TLS errors, only this fixed phrase. A
        // rejected certificate is `InvalidData`; other I/O errors are a lost connection.
        let handshake = e.to_string().starts_with("error performing TLS handshake");
        let mut source = std::error::Error::source(e);
        while let Some(s) = source {
            if let Some(io) = s.downcast_ref::<std::io::Error>() {
                return if handshake && io.kind() == std::io::ErrorKind::InvalidData {
                    ErrorKind::Tls
                } else {
                    ErrorKind::Connection
                };
            }
            source = s.source();
        }
        return if handshake {
            ErrorKind::Tls
        } else if e.is_closed() {
            ErrorKind::Connection
        } else {
            ErrorKind::Query
        };
    };
    match code.code() {
        "23505" => ErrorKind::UniqueViolation,
        "23503" => ErrorKind::ForeignKeyViolation,
        "23502" => ErrorKind::NotNullViolation,
        "23514" => ErrorKind::CheckViolation,
        "40001" => ErrorKind::SerializationFailure,
        "40P01" => ErrorKind::Deadlock,
        "55P03" => ErrorKind::LockNotAvailable,
        "57014" => ErrorKind::QueryCanceled,
        "53300" => ErrorKind::TooManyConnections,
        "25P02" => ErrorKind::TransactionAborted,
        c if c.starts_with("28") => ErrorKind::Authentication,
        _ if is_session_loss(code) => ErrorKind::Connection,
        _ => ErrorKind::Query,
    }
}

/// Describe a driver error without any text that could carry data.
fn describe(e: &tokio_postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => {
            let mut out = format!("SQLSTATE {} ({:?})", db.code().code(), postgres_kind(e));
            if let Some(table) = db.table() {
                out.push_str(&format!(", table \"{table}\""));
            }
            if let Some(column) = db.column() {
                out.push_str(&format!(", column \"{column}\""));
            }
            if let Some(constraint) = db.constraint() {
                out.push_str(&format!(", constraint \"{constraint}\""));
            }
            out
        }
        None => {
            // The driver appends its cause after ": "; the head is a fixed phrase.
            let text = e.to_string();
            let cause = std::error::Error::source(e).map(|s| format!(": {s}"));
            cause
                .and_then(|c| text.strip_suffix(c.as_str()).map(str::to_owned))
                .unwrap_or(text)
        }
    }
}

fn describe_opt(e: &Option<tokio_postgres::Error>) -> String {
    e.as_ref()
        .map_or_else(|| "a previous commit is unresolved".into(), describe)
}

impl fmt::Debug for OrmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OrmError({:?}: {self})", self.kind())
    }
}
