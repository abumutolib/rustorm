pub mod config;
pub mod context;
pub mod dbset;
pub mod entity;
pub mod error;
pub mod interceptor;
pub mod migration;
pub mod pool;
pub mod prelude;
pub mod query;
pub mod relation;
pub mod seed;
pub mod tracking;
pub mod types;

// Core re-exports
pub use config::DbConfig;
pub use context::DbContext;
pub use dbset::DbSet;
pub use entity::Entity;
pub use error::{OrmError, OrmResult};

// Re-export derive macro (coexists with Entity trait — different namespace)
pub use rustorm_macros::Entity;

/// Hidden re-exports used by the derive macro's generated code.
/// Do not use directly.
#[doc(hidden)]
pub mod __private {
    pub use crate::migration::schema::{ColumnDef, ForeignKeyConstraint, TableDef};
    pub use crate::relation::types::ForeignKeyDef;
    pub use postgres::types::ToSql;
    pub use postgres::Row;
}
