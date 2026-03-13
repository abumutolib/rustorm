//! Convenience re-exports for common usage.
//!
//! ```
//! use rustorm::prelude::*;
//! ```

pub use crate::entity::Entity;
pub use crate::dbset::DbSet;
pub use crate::context::DbContext;
pub use crate::config::DbConfig;
pub use crate::error::{OrmError, OrmResult};
pub use crate::query::builder::{QueryBuilder, OrBuilder, SortOrder};
pub use crate::tracking::state::EntityState;
pub use crate::tracking::tracker::ChangeSummary;
pub use crate::relation::types::{Related, WithOne, ForeignKeyDef, RelationType, CascadeType};
pub use crate::relation::include::{IncludeMany, IncludeOne};

// Re-export the derive macro (lives in macro namespace, no conflict with Entity trait)
pub use rustorm_macros::Entity;
