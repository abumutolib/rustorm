pub mod entity;
pub mod dbset;
pub mod context;
pub mod config;
pub mod error;
pub mod types;
pub mod query;
pub mod tracking;
pub mod relation;
pub mod migration;
pub mod interceptor;
pub mod pool;
pub mod seed;
pub mod prelude;

// Core re-exports
pub use entity::Entity;
pub use dbset::DbSet;
pub use context::DbContext;
pub use config::DbConfig;
pub use error::{OrmError, OrmResult};

// Re-export derive macro (coexists with Entity trait — different namespace)
pub use rustorm_macros::Entity;

/// Hidden re-exports used by the derive macro's generated code.
/// Do not use directly.
#[doc(hidden)]
pub mod __private {
    pub use postgres::types::ToSql;
    pub use postgres::Row;
    pub use crate::relation::types::ForeignKeyDef;
    pub use crate::migration::schema::{TableDef, ColumnDef, ForeignKeyConstraint};
}

