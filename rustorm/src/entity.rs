use postgres::types::ToSql;
use postgres::Row;
use crate::relation::types::ForeignKeyDef;

/// Core trait for mapping Rust structs to database tables.
///
/// This is the foundation of the ORM — every struct that represents
/// a database table must implement this trait.
///
/// Use `#[derive(Entity)]` from `rustorm-macros` to auto-implement this trait.
pub trait Entity: Sized {
    /// Returns the database table name
    fn table_name() -> &'static str;

    /// Returns all column names in order
    fn columns() -> &'static [&'static str];

    /// Returns the primary key column name
    fn primary_key() -> &'static str;

    /// Returns the primary key value as a SQL parameter
    fn primary_key_value(&self) -> &(dyn ToSql + Sync);

    /// Returns column names for INSERT (excludes auto-increment columns)
    fn insert_columns() -> &'static [&'static str];

    /// Returns all field values as SQL parameters (in column order)
    fn to_params(&self) -> Vec<&(dyn ToSql + Sync)>;

    /// Returns field values for INSERT (excludes auto-increment)
    fn insert_params(&self) -> Vec<&(dyn ToSql + Sync)>;

    /// Constructs an entity instance from a database row
    fn from_row(row: &Row) -> Self;

    // ─── Owned parameter methods (for change tracking) ────────

    /// Returns owned INSERT params (cloned). Used by the change tracker
    /// to store parameters that outlive the entity reference.
    fn insert_params_owned(&self) -> Vec<Box<dyn ToSql + Sync + Send>>;

    /// Returns the primary key value as an owned Box. Used by the change
    /// tracker for DELETE/UPDATE operations.
    fn primary_key_value_owned(&self) -> Box<dyn ToSql + Sync + Send>;

    // ─── Relationship metadata ─────────────────────────────────

    /// Returns foreign key definitions for this entity.
    /// Auto-generated from `#[foreign_key("table", "column")]` attributes.
    fn foreign_keys() -> Vec<ForeignKeyDef> {
        Vec::new()
    }
}
