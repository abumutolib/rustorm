use super::schema::{ColumnDef, ForeignKeyConstraint, TableDef};

/// A single migration operation that can be applied to the database.
#[derive(Debug, Clone)]
pub enum MigrationOp {
    /// Create a new table
    CreateTable(TableDef),
    /// Drop an existing table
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
    /// Change a column's type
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
    /// Drop a foreign key constraint
    DropForeignKey { table_name: String, column: String },
    /// Execute arbitrary SQL
    RawSql(String),
}

impl MigrationOp {
    /// Generate the SQL for this operation.
    pub fn to_sql(&self) -> String {
        match self {
            MigrationOp::CreateTable(table) => table.to_create_sql(),

            MigrationOp::DropTable { table_name } => {
                format!("DROP TABLE IF EXISTS {} CASCADE", table_name)
            }

            MigrationOp::AddColumn { table_name, column } => {
                let mut sql = format!(
                    "ALTER TABLE {} ADD COLUMN {} {}",
                    table_name, column.name, column.sql_type
                );
                if !column.nullable {
                    sql.push_str(" NOT NULL");
                }
                sql
            }

            MigrationOp::DropColumn {
                table_name,
                column_name,
            } => {
                format!(
                    "ALTER TABLE {} DROP COLUMN IF EXISTS {}",
                    table_name, column_name
                )
            }

            MigrationOp::AlterColumnType {
                table_name,
                column_name,
                new_type,
            } => {
                format!(
                    "ALTER TABLE {} ALTER COLUMN {} TYPE {} USING {}::{}",
                    table_name, column_name, new_type, column_name, new_type
                )
            }

            MigrationOp::AddForeignKey { table_name, fk } => {
                format!(
                    "ALTER TABLE {} ADD CONSTRAINT fk_{}_{} FOREIGN KEY ({}) REFERENCES {} ({})",
                    table_name,
                    table_name,
                    fk.column,
                    fk.column,
                    fk.referenced_table,
                    fk.referenced_column
                )
            }

            MigrationOp::DropForeignKey { table_name, column } => {
                format!(
                    "ALTER TABLE {} DROP CONSTRAINT IF EXISTS fk_{}_{}",
                    table_name, table_name, column
                )
            }

            MigrationOp::RawSql(sql) => sql.clone(),
        }
    }
}

impl std::fmt::Display for MigrationOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MigrationOp::CreateTable(t) => write!(f, "CreateTable({})", t.name),
            MigrationOp::DropTable { table_name } => write!(f, "DropTable({})", table_name),
            MigrationOp::AddColumn { table_name, column } => {
                write!(f, "AddColumn({}.{})", table_name, column.name)
            }
            MigrationOp::DropColumn {
                table_name,
                column_name,
            } => {
                write!(f, "DropColumn({}.{})", table_name, column_name)
            }
            MigrationOp::AlterColumnType {
                table_name,
                column_name,
                new_type,
            } => {
                write!(
                    f,
                    "AlterColumnType({}.{} → {})",
                    table_name, column_name, new_type
                )
            }
            MigrationOp::AddForeignKey { table_name, fk } => {
                write!(
                    f,
                    "AddForeignKey({}.{} → {}.{})",
                    table_name, fk.column, fk.referenced_table, fk.referenced_column
                )
            }
            MigrationOp::DropForeignKey { table_name, column } => {
                write!(f, "DropForeignKey({}.{})", table_name, column)
            }
            MigrationOp::RawSql(s) => write!(f, "RawSql({}...)", &s[..s.len().min(40)]),
        }
    }
}
