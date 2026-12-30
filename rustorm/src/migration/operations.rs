use super::schema::{ColumnDef, ForeignKeyConstraint, TableDef};
use crate::error::{OrmError, OrmResult};
use crate::sql::{ident_parts, quote_ident};

/// A single migration operation that can be applied to the database.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum MigrationOp {
    /// Create a new table
    CreateTable(TableDef),
    /// Drop an existing table. Fails if other objects depend on it.
    DropTable { table_name: String },
    /// Add a new column to an existing table
    AddColumn {
        table_name: String,
        column: ColumnDef,
    },
    /// Drop a column from an existing table
    DropColumn {
        table_name: String,
        column_name: String,
    },
    /// Rename a column, keeping its data. Never generated automatically: a diff
    /// cannot tell a rename from a drop plus an add.
    RenameColumn {
        table_name: String,
        from: String,
        to: String,
    },
    /// Change a column's type. `new_type` is **trusted** SQL.
    AlterColumnType {
        table_name: String,
        column_name: String,
        new_type: String,
    },
    /// Add a foreign key constraint
    AddForeignKey {
        table_name: String,
        fk: ForeignKeyConstraint,
    },
    /// Drop the foreign keys of one column, whatever their names are
    DropForeignKey { table_name: String, column: String },
    /// Forbid NULL in a column. Fails, changing nothing, if a row holds NULL.
    SetNotNull {
        table_name: String,
        column_name: String,
    },
    /// Allow NULL in a column
    DropNotNull {
        table_name: String,
        column_name: String,
    },
    /// Set (**trusted** SQL) or remove a column's default. Existing rows keep their values.
    SetDefault {
        table_name: String,
        column_name: String,
        default: Option<String>,
    },
    /// Add a primary key to a table without one. Fails on NULL or duplicate values.
    AddPrimaryKey {
        table_name: String,
        column_name: String,
    },
    /// Replace the primary key, whatever it covers. Fails if foreign keys reference the old one.
    ChangePrimaryKey {
        table_name: String,
        column_name: String,
    },
    /// A difference that Rustorm sees but cannot resolve. It is reported and never executed.
    Unsupported {
        table_name: String,
        difference: String,
    },
    /// Execute arbitrary **trusted** SQL. It is not inspected, so it counts as destructive
    /// and needs a confirmation of its own, [`Migration::allow_raw_sql`](super::migrator::Migration::allow_raw_sql).
    RawSql(String),
}

/// What applying an operation can do to existing data and clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum MigrationRisk {
    /// Existing data and queries are unaffected.
    Additive,
    /// The server validates it against existing rows and rejects it as a whole if they do not
    /// fit; or it can break running clients. It never changes a stored value.
    PotentiallyIncompatible,
    /// Rewrites existing values: needs an explicit migration.
    DataTransforming,
    /// Loses data or an integrity guarantee, or may do so (raw SQL).
    Destructive,
    /// Reported only; needs a hand-written migration.
    Unsupported,
}

impl MigrationOp {
    pub fn risk(&self) -> MigrationRisk {
        match self {
            MigrationOp::CreateTable(_) => MigrationRisk::Additive,
            MigrationOp::AddColumn { column, .. }
                if column.nullable || column.is_auto_increment || column.default.is_some() =>
            {
                MigrationRisk::Additive
            }
            MigrationOp::AddColumn { .. }
            | MigrationOp::AddForeignKey { .. }
            | MigrationOp::RenameColumn { .. }
            | MigrationOp::SetNotNull { .. }
            | MigrationOp::DropNotNull { .. }
            | MigrationOp::AddPrimaryKey { .. } => MigrationRisk::PotentiallyIncompatible,
            MigrationOp::SetDefault { .. } => MigrationRisk::Additive,
            MigrationOp::AlterColumnType { .. } => MigrationRisk::DataTransforming,
            MigrationOp::DropTable { .. }
            | MigrationOp::DropColumn { .. }
            | MigrationOp::DropForeignKey { .. }
            | MigrationOp::ChangePrimaryKey { .. }
            | MigrationOp::RawSql(_) => MigrationRisk::Destructive,
            MigrationOp::Unsupported { .. } => MigrationRisk::Unsupported,
        }
    }

    /// Whether this is SQL that Rustorm did not generate and therefore cannot assess.
    pub fn is_raw(&self) -> bool {
        matches!(self, MigrationOp::RawSql(_))
    }

    /// Generate the SQL for this operation. Fails on an invalid identifier.
    pub fn try_to_sql(&self) -> OrmResult<String> {
        Ok(match self {
            MigrationOp::CreateTable(table) => table.try_to_create_sql()?,
            MigrationOp::DropTable { table_name } => {
                format!("DROP TABLE IF EXISTS {}", quote_ident(table_name)?)
            }
            MigrationOp::AddColumn { table_name, column } => format!(
                "ALTER TABLE {} ADD COLUMN {}",
                quote_ident(table_name)?,
                column.definition_without_key(&quote_ident(&column.name)?)
            ),
            MigrationOp::DropColumn {
                table_name,
                column_name,
            } => format!(
                "ALTER TABLE {} DROP COLUMN IF EXISTS {}",
                quote_ident(table_name)?,
                quote_ident(column_name)?
            ),
            MigrationOp::RenameColumn {
                table_name,
                from,
                to,
            } => format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                quote_ident(table_name)?,
                quote_ident(from)?,
                quote_ident(to)?
            ),
            MigrationOp::AlterColumnType {
                table_name,
                column_name,
                new_type,
            } => {
                let column = quote_ident(column_name)?;
                format!(
                    "ALTER TABLE {} ALTER COLUMN {column} TYPE {new_type} USING {column}::{new_type}",
                    quote_ident(table_name)?
                )
            }
            MigrationOp::AddForeignKey { table_name, fk } => format!(
                "ALTER TABLE {} ADD {}",
                quote_ident(table_name)?,
                fk.constraint_sql(table_name)?
            ),
            MigrationOp::DropForeignKey { table_name, column } => {
                let table = literal(&quote_ident(table_name)?);
                let column = literal(&ident_parts(column)?.concat());
                let body = format!(
                    "DECLARE fk name; BEGIN \
                     FOR fk IN SELECT c.conname FROM pg_constraint c \
                     JOIN pg_attribute a ON a.attrelid = c.conrelid AND c.conkey = ARRAY[a.attnum] \
                     WHERE c.conrelid = {table}::regclass AND c.contype = 'f' \
                     AND a.attname = {column} LOOP \
                     EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', {table}::regclass, fk); \
                     END LOOP; END"
                );
                format!("DO {}", literal(&body))
            }
            MigrationOp::SetNotNull {
                table_name,
                column_name,
            } => alter_column(table_name, column_name, "SET NOT NULL")?,
            MigrationOp::DropNotNull {
                table_name,
                column_name,
            } => alter_column(table_name, column_name, "DROP NOT NULL")?,
            MigrationOp::SetDefault {
                table_name,
                column_name,
                default,
            } => match default {
                Some(sql) => alter_column(table_name, column_name, &format!("SET DEFAULT {sql}"))?,
                None => alter_column(table_name, column_name, "DROP DEFAULT")?,
            },
            MigrationOp::AddPrimaryKey {
                table_name,
                column_name,
            } => format!(
                "ALTER TABLE {} ADD PRIMARY KEY ({})",
                quote_ident(table_name)?,
                quote_ident(column_name)?
            ),
            MigrationOp::ChangePrimaryKey {
                table_name,
                column_name,
            } => {
                // The constraint's name is not known here. It is already gone if a column of
                // it was dropped.
                let table = literal(&quote_ident(table_name)?);
                let column = literal(&quote_ident(column_name)?);
                let body = format!(
                    "DECLARE pk name; BEGIN \
                     FOR pk IN SELECT conname FROM pg_constraint \
                     WHERE conrelid = {table}::regclass AND contype = 'p' LOOP \
                     EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', {table}::regclass, pk); \
                     END LOOP; \
                     EXECUTE format('ALTER TABLE %s ADD PRIMARY KEY (%s)', {table}::regclass, {column}); \
                     END"
                );
                format!("DO {}", literal(&body))
            }
            MigrationOp::Unsupported { .. } => {
                return Err(OrmError::Migration(format!(
                    "{self} needs a hand-written migration"
                )))
            }
            MigrationOp::RawSql(sql) => sql.clone(),
        })
    }

    /// Like [`try_to_sql`](Self::try_to_sql).
    ///
    /// # Panics
    /// If a table or column name is not a valid identifier.
    pub fn to_sql(&self) -> String {
        self.try_to_sql().expect("valid identifiers")
    }
}

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn alter_column(table: &str, column: &str, action: &str) -> OrmResult<String> {
    Ok(format!(
        "ALTER TABLE {} ALTER COLUMN {} {action}",
        quote_ident(table)?,
        quote_ident(column)?
    ))
}

impl std::fmt::Display for MigrationOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MigrationOp::CreateTable(t) => write!(f, "CreateTable({})", t.name),
            MigrationOp::DropTable { table_name } => write!(f, "DropTable({table_name})"),
            MigrationOp::AddColumn { table_name, column } => {
                write!(f, "AddColumn({table_name}.{})", column.name)
            }
            MigrationOp::DropColumn {
                table_name,
                column_name,
            } => write!(f, "DropColumn({table_name}.{column_name})"),
            MigrationOp::RenameColumn {
                table_name,
                from,
                to,
            } => write!(f, "RenameColumn({table_name}.{from} → {to})"),
            MigrationOp::AlterColumnType {
                table_name,
                column_name,
                new_type,
            } => write!(
                f,
                "AlterColumnType({table_name}.{column_name} → {new_type})"
            ),
            MigrationOp::AddForeignKey { table_name, fk } => write!(
                f,
                "AddForeignKey({table_name}.{} → {}.{})",
                fk.column, fk.referenced_table, fk.referenced_column
            ),
            MigrationOp::DropForeignKey { table_name, column } => {
                write!(f, "DropForeignKey({table_name}.{column})")
            }
            MigrationOp::SetNotNull {
                table_name,
                column_name,
            } => write!(f, "SetNotNull({table_name}.{column_name})"),
            MigrationOp::DropNotNull {
                table_name,
                column_name,
            } => write!(f, "DropNotNull({table_name}.{column_name})"),
            MigrationOp::SetDefault {
                table_name,
                column_name,
                default,
            } => match default {
                Some(sql) => write!(
                    f,
                    "SetDefault({table_name}.{column_name} = {})",
                    crate::sql::redact_sql(sql)
                ),
                None => write!(f, "DropDefault({table_name}.{column_name})"),
            },
            MigrationOp::AddPrimaryKey {
                table_name,
                column_name,
            } => write!(f, "AddPrimaryKey({table_name}.{column_name})"),
            MigrationOp::ChangePrimaryKey {
                table_name,
                column_name,
            } => write!(f, "ChangePrimaryKey({table_name} → {column_name})"),
            MigrationOp::Unsupported {
                table_name,
                difference,
            } => write!(f, "Unsupported({table_name}: {difference})"),
            MigrationOp::RawSql(s) => {
                // Redacted: this text reaches errors, and SQL may contain a password.
                let text = crate::sql::redact_sql(s);
                write!(
                    f,
                    "RawSql({}...)",
                    text.chars().take(40).collect::<String>()
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_do_not_reveal_literals() {
        let op = MigrationOp::RawSql("CREATE USER app PASSWORD 'hunter2'".into());
        assert_eq!(op.to_string(), "RawSql(CREATE USER app PASSWORD ?...)");
    }
}
