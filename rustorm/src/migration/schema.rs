use crate::driver::Driver;
use crate::error::OrmResult;
use crate::sql::{ident_parts, quote_exact, quote_ident};
use std::fmt;

/// Describes a single column in a table schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDef {
    /// Column name in the database
    pub name: String,
    /// SQL type string (e.g., "INTEGER", "TEXT", "SERIAL"); trusted, not quoted
    pub sql_type: String,
    /// Whether this column is the primary key
    pub is_primary_key: bool,
    /// Whether this column is nullable
    pub nullable: bool,
    /// Whether this column is auto-increment (SERIAL/BIGSERIAL)
    pub is_auto_increment: bool,
    /// Default expression, e.g. `now()`; trusted, not quoted. In a definition from code,
    /// `None` means "not managed": a default found in the database is left alone.
    pub default: Option<String>,
}

impl ColumnDef {
    fn definition(&self, name: &str) -> String {
        let key = if self.is_primary_key {
            " PRIMARY KEY"
        } else {
            ""
        };
        format!("{}{key}", self.definition_without_key(name))
    }

    pub(crate) fn definition_without_key(&self, name: &str) -> String {
        let null = if self.nullable && !self.is_primary_key {
            ""
        } else {
            " NOT NULL"
        };
        let default = match &self.default {
            Some(expression) => format!(" DEFAULT {expression}"),
            None => String::new(),
        };
        format!("{name} {}{null}{default}", self.sql_type)
    }
}

impl fmt::Display for ColumnDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.definition(&self.name))
    }
}

/// Describes a foreign key constraint on a table.
#[derive(Debug, Clone, PartialEq)]
pub struct ForeignKeyConstraint {
    /// Column on this table
    pub column: String,
    /// Referenced table name
    pub referenced_table: String,
    /// Referenced column name
    pub referenced_column: String,
}

impl ForeignKeyConstraint {
    pub(crate) fn constraint_sql(&self, table: &str) -> OrmResult<String> {
        Ok(format!(
            "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
            constraint_name(table, &self.column)?,
            quote_ident(&self.column)?,
            quote_ident(&self.referenced_table)?,
            quote_ident(&self.referenced_column)?
        ))
    }
}

/// `fk_<table>_<column>`, quoted. PostgreSQL truncates long names consistently
/// on creation and on lookup.
pub(crate) fn constraint_name(table: &str, column: &str) -> OrmResult<String> {
    let table = ident_parts(table)?.pop().unwrap_or_default();
    let column = ident_parts(column)?.pop().unwrap_or_default();
    Ok(quote_exact(&format!("fk_{table}_{column}")))
}

/// Describes the full schema of a single database table.
#[derive(Debug, Clone)]
pub struct TableDef {
    /// Table name, optionally `schema.table`
    pub name: String,
    /// Column definitions
    pub columns: Vec<ColumnDef>,
    /// Foreign keys on this table
    pub foreign_keys: Vec<ForeignKeyConstraint>,
}

impl TableDef {
    /// Find a column by name.
    pub fn column(&self, name: &str) -> Option<&ColumnDef> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// Generate the CREATE TABLE SQL statement. Fails on an invalid identifier.
    pub fn try_to_create_sql(&self) -> OrmResult<String> {
        let mut parts = Vec::new();
        for column in &self.columns {
            parts.push(column.definition(&quote_ident(&column.name)?));
        }
        for fk in &self.foreign_keys {
            parts.push(fk.constraint_sql(&self.name)?);
        }
        Ok(format!(
            "CREATE TABLE IF NOT EXISTS {} (\n  {}\n)",
            quote_ident(&self.name)?,
            parts.join(",\n  ")
        ))
    }

    /// Like [`try_to_create_sql`](Self::try_to_create_sql).
    ///
    /// # Panics
    /// If a table or column name is not a valid identifier; `#[derive(Entity)]`
    /// checks them at compile time.
    pub fn to_create_sql(&self) -> String {
        self.try_to_create_sql().expect("valid identifiers")
    }

    /// Generate the DROP TABLE SQL, which fails while other objects depend on the table.
    ///
    /// # Panics
    /// If the table name is not a valid identifier.
    pub fn to_drop_sql(&self) -> String {
        let table = quote_ident(&self.name).expect("valid identifiers");
        format!("DROP TABLE IF EXISTS {table}")
    }
}

/// Read a table's schema from the catalog. `None` if it does not exist.
///
/// An unqualified name is looked up through `search_path`, as in queries.
/// Constraints spanning several columns are not represented.
#[cfg(feature = "sync")]
pub fn read_table_schema(
    client: &mut crate::driver::BlockingClient,
    table_name: &str,
) -> OrmResult<Option<TableDef>> {
    crate::driver::block_ready(load_table(client, table_name))
}

pub(crate) async fn load_table<C: Driver>(
    client: &mut C,
    table_name: &str,
) -> OrmResult<Option<TableDef>> {
    let quoted = quote_ident(table_name)?;
    let rows = client
        .query("SELECT to_regclass($1)::oid", &[&quoted])
        .await?;
    let Some(oid) = rows[0].try_get::<_, Option<u32>>(0)? else {
        return Ok(None);
    };

    let rows = client
        .query(
            "SELECT a.attname::text, t.typname::text, format_type(a.atttypid, a.atttypmod),
                    NOT a.attnotnull,
                    COALESCE(pg_get_expr(d.adbin, d.adrelid) LIKE 'nextval(%', FALSE)
                        OR a.attidentity <> '',
                    CASE WHEN a.attgenerated = '' THEN pg_get_expr(d.adbin, d.adrelid) END,
                    EXISTS (SELECT 1 FROM pg_constraint c
                            WHERE c.conrelid = a.attrelid AND c.contype = 'p'
                              AND a.attnum = ANY (c.conkey))
             FROM pg_attribute a
             JOIN pg_type t ON t.oid = a.atttypid
             LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
             WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
             ORDER BY a.attnum",
            &[&oid],
        )
        .await?;
    let mut columns = Vec::new();
    for row in &rows {
        let is_auto_increment = row.try_get(4)?;
        columns.push(ColumnDef {
            name: row.try_get(0)?,
            sql_type: normalize_pg_type(row.try_get(1)?, row.try_get(2)?, is_auto_increment),
            nullable: row.try_get(3)?,
            is_auto_increment,
            // The sequence behind an auto-increment column is not a default of its own.
            default: row
                .try_get::<_, Option<_>>(5)?
                .filter(|_| !is_auto_increment),
            is_primary_key: row.try_get(6)?,
        });
    }

    let rows = client
        .query(
            "SELECT a.attname::text,
                    CASE WHEN pg_table_is_visible(r.oid) THEN r.relname::text
                         ELSE n.nspname || '.' || r.relname END,
                    f.attname::text
             FROM pg_constraint c
             JOIN pg_class r ON r.oid = c.confrelid
             JOIN pg_namespace n ON n.oid = r.relnamespace
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
             JOIN pg_attribute f ON f.attrelid = c.confrelid AND f.attnum = c.confkey[1]
             WHERE c.conrelid = $1 AND c.contype = 'f' AND cardinality(c.conkey) = 1
             ORDER BY c.conname",
            &[&oid],
        )
        .await?;
    let mut foreign_keys = Vec::new();
    for row in &rows {
        foreign_keys.push(ForeignKeyConstraint {
            column: row.try_get(0)?,
            referenced_table: row.try_get(1)?,
            referenced_column: row.try_get(2)?,
        });
    }

    Ok(Some(TableDef {
        name: table_name.to_string(),
        columns,
        foreign_keys,
    }))
}

/// The spelling Rustorm uses for a catalog type; `full` is `format_type`'s output.
fn normalize_pg_type(typname: &str, full: &str, is_auto: bool) -> String {
    if let Some(element) = typname.strip_prefix('_') {
        let element_full = full.strip_suffix("[]").unwrap_or(full);
        return format!("{}[]", normalize_pg_type(element, element_full, false));
    }
    match (typname, is_auto) {
        ("int2", true) => "SMALLSERIAL",
        ("int4", true) => "SERIAL",
        ("int8", true) => "BIGSERIAL",
        ("int2", _) => "SMALLINT",
        ("int4", _) => "INTEGER",
        ("int8", _) => "BIGINT",
        ("float4", _) => "REAL",
        ("float8", _) => "DOUBLE PRECISION",
        ("bool", _) => "BOOLEAN",
        ("timestamp", _) if !full.contains('(') => "TIMESTAMP",
        ("timestamptz", _) if !full.contains('(') => "TIMESTAMPTZ",
        ("time", _) if !full.contains('(') => "TIME",
        ("varchar", _) => return full.to_uppercase().replace("CHARACTER VARYING", "VARCHAR"),
        _ => return full.to_uppercase(),
    }
    .to_string()
}
