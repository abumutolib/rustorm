//! Convenience re-exports for common usage.
//!
//! ```
//! use rustorm::prelude::*;
//! ```

pub use crate::config::DbConfig;
pub use crate::context::DbContext;
pub use crate::dbset::DbSet;
pub use crate::entity::Entity;
pub use crate::error::{OrmError, OrmResult};
pub use crate::interceptor::{PrintLogger, QueryEvent, QueryInterceptor, SlowQueryLogger};
pub use crate::migration::migrator::{MigrationResult, Migrator};
pub use crate::migration::operations::MigrationOp;
pub use crate::migration::schema::{ColumnDef, ForeignKeyConstraint, TableDef};
pub use crate::pool::{ConnectionPool, PooledConnection};
pub use crate::query::builder::{OrBuilder, QueryBuilder, SortOrder};
pub use crate::relation::include::{IncludeMany, IncludeOne};
pub use crate::relation::types::{CascadeType, ForeignKeyDef, Related, RelationType, WithOne};
pub use crate::seed::DbSeeder;
pub use crate::tracking::state::EntityState;
pub use crate::tracking::tracker::ChangeSummary;

// Re-export the derive macro (lives in macro namespace, no conflict with Entity trait)
pub use rustorm_macros::Entity;
