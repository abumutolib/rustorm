//! Entity Framework-style ORM for PostgreSQL.
//!
//! The same API is available on two providers, selected by Cargo features:
//!
//! | Feature | Default | Provides |
//! |---|---|---|
//! | `sync` | yes | [`DbContext`], [`ConnectionPool`](pool::ConnectionPool) on `postgres` |
//! | `async` | | `AsyncDbContext`, `AsyncConnectionPool` on `tokio-postgres` |
//! | `time` | yes | date and time types of the `time` crate |
//! | `chrono` | | the same for `chrono`, for existing code |
//! | `tls-rustls` | | verified TLS for the enabled providers |
//! | `tracing` | | `TracingInterceptor` and pool/transaction events |
//! | `json` | | `serde_json::Value` as JSONB |
//! | `decimal` | | `rust_decimal::Decimal` as NUMERIC |

#[cfg(not(any(feature = "sync", feature = "async")))]
compile_error!("rustorm needs at least one provider: enable the `sync` or `async` feature");

pub mod config;
pub mod context;
pub mod dbset;
#[doc(hidden)]
pub mod driver;
pub mod entity;
pub mod error;
pub mod interceptor;
pub mod migration;
pub mod pool;
pub mod prelude;
pub mod query;
pub mod relation;
#[cfg(feature = "sync")]
pub mod seed;
pub mod sql;
mod statements;
#[cfg(feature = "tls-rustls")]
pub mod tls;
pub mod tracking;
pub mod transaction;
pub mod types;

// Core re-exports
pub use config::DbConfig;
#[cfg(feature = "async")]
pub use context::AsyncDbContext;
pub use context::Context;
#[cfg(feature = "sync")]
pub use context::DbContext;
pub use dbset::DbSet;
pub use entity::Entity;
pub use error::{ErrorKind, OrmError, OrmResult};
pub use statements::StatementCacheStats;
pub use transaction::Transaction;

/// The driver crate, for its `types`, `Row` and `error` modules.
pub use tokio_postgres;

/// A [`DbSet`] on the async provider.
#[cfg(feature = "async")]
pub type AsyncDbSet<'a, T> = DbSet<'a, T, driver::AsyncClient>;
/// A [`QueryBuilder`](query::builder::QueryBuilder) on the async provider.
#[cfg(feature = "async")]
pub type AsyncQueryBuilder<'a, T> = query::builder::QueryBuilder<'a, T, driver::AsyncClient>;
/// A [`Transaction`] on the async provider.
#[cfg(feature = "async")]
pub type AsyncTransaction<'a> = Transaction<'a, driver::AsyncClient>;

// Re-export derive macro (coexists with Entity trait — different namespace)
pub use rustorm_macros::Entity;

/// Hidden re-exports used by the derive macro's generated code.
/// Do not use directly.
#[doc(hidden)]
pub mod __private {
    pub use crate::migration::schema::{ColumnDef, ForeignKeyConstraint, TableDef};
    pub use crate::query::column::Column;
    pub use crate::relation::types::ForeignKeyDef;
    pub use crate::types::{column_type, TypeMapping};
    pub use tokio_postgres::types::ToSql;
    pub use tokio_postgres::Row;
}

/// Compiles the code in the README.
#[cfg(all(doctest, feature = "sync", feature = "async", feature = "tls-rustls"))]
#[doc = include_str!("../../README.md")]
struct Readme;
