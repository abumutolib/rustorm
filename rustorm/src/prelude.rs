//! Convenience re-exports for common usage.
//!
//! ```
//! use rustorm::prelude::*;
//! ```

pub use crate::config::{DbConfig, TlsMode};
pub use crate::context::Context;
#[cfg(feature = "sync")]
pub use crate::context::DbContext;
pub use crate::dbset::DbSet;
pub use crate::entity::Entity;
pub use crate::error::{ErrorKind, OrmError, OrmResult};
#[cfg(feature = "tracing")]
pub use crate::interceptor::TracingInterceptor;
pub use crate::interceptor::{PrintLogger, QueryEvent, QueryInterceptor, SlowQueryLogger};
pub use crate::migration::migrator::{
    Migration, MigrationResult, MigrationState, Migrator, PlannedOperation,
};
pub use crate::migration::operations::{MigrationOp, MigrationRisk};
pub use crate::migration::schema::{ColumnDef, ForeignKeyConstraint, TableDef};
#[cfg(feature = "async")]
pub use crate::pool::AsyncConnectionPool;
pub use crate::pool::PoolStats;
#[cfg(feature = "sync")]
pub use crate::pool::{ConnectionPool, PooledConnection};
pub use crate::query::builder::{OrBuilder, QueryBuilder, SetBuilder, SortOrder};
pub use crate::query::column::Column;
pub use crate::query::Filter;
pub use crate::relation::include::{IncludeMany, IncludeOne};
pub use crate::relation::types::{CascadeType, ForeignKeyDef, Related, RelationType, WithOne};
#[cfg(feature = "sync")]
pub use crate::seed::DbSeeder;
#[cfg(feature = "tls-rustls")]
pub use crate::tls::TlsConfig;
pub use crate::tracking::state::EntityState;
pub use crate::tracking::tracker::ChangeSummary;
#[cfg(feature = "async")]
pub use crate::transaction::Attempts;
pub use crate::transaction::{IsolationLevel, RetryPolicy, Transaction, TransactionOptions};
#[cfg(feature = "async")]
pub use crate::{AsyncDbContext, AsyncDbSet, AsyncQueryBuilder, AsyncTransaction};

// Re-export the derive macro (lives in macro namespace, no conflict with Entity trait)
pub use rustorm_macros::Entity;
