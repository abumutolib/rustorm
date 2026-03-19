use crate::error::OrmResult;
use super::operations::MigrationOp;
use super::schema::TableDef;
use super::diff;

/// Manages migration execution with a history tracking table.
///
/// The `__rustorm_migrations` table stores applied migration names
/// so the same migration is never applied twice.
pub struct Migrator<'a> {
    client: &'a mut postgres::Client,
}

impl<'a> Migrator<'a> {
    pub fn new(client: &'a mut postgres::Client) -> Self {
        Migrator { client }
    }

    /// Ensure the migration history table exists.
    fn ensure_history_table(&mut self) -> OrmResult<()> {
        self.client.execute(
            "CREATE TABLE IF NOT EXISTS __rustorm_migrations (
                id SERIAL PRIMARY KEY,
                name VARCHAR(255) NOT NULL UNIQUE,
                applied_at TIMESTAMP NOT NULL DEFAULT NOW()
            )",
            &[],
        )?;
        Ok(())
    }

    /// Check if a named migration has already been applied.
    pub fn is_applied(&mut self, name: &str) -> OrmResult<bool> {
        self.ensure_history_table()?;
        let row = self.client.query_one(
            "SELECT EXISTS(SELECT 1 FROM __rustorm_migrations WHERE name = $1)",
            &[&name],
        )?;
        Ok(row.get(0))
    }

    /// List all applied migrations.
    pub fn applied_migrations(&mut self) -> OrmResult<Vec<String>> {
        self.ensure_history_table()?;
        let rows = self.client.query(
            "SELECT name FROM __rustorm_migrations ORDER BY id",
            &[],
        )?;
        Ok(rows.iter().map(|r| r.get(0)).collect())
    }

    /// Apply a named migration (a list of operations) in a single transaction.
    ///
    /// If the migration was already applied, returns `Ok(0)`.
    /// Records the migration name in `__rustorm_migrations` on success.
    pub fn apply(
        &mut self,
        name: &str,
        ops: &[MigrationOp],
    ) -> OrmResult<u64> {
        self.ensure_history_table()?;

        if self.is_applied(name)? {
            return Ok(0);
        }

        let mut total = 0u64;
        let mut tx = self.client.transaction()?;

        for op in ops {
            let sql = op.to_sql();
            total += tx.execute(sql.as_str(), &[])?;
        }

        tx.execute(
            "INSERT INTO __rustorm_migrations (name) VALUES ($1)",
            &[&name],
        )?;
        tx.commit()?;

        Ok(total)
    }

    /// Auto-migrate: compare desired table definitions against the database
    /// and apply all necessary changes in a single transaction.
    ///
    /// The migration is recorded as `auto_<timestamp>`.
    pub fn auto_migrate(
        &mut self,
        desired_tables: &[TableDef],
    ) -> OrmResult<MigrationResult> {
        self.ensure_history_table()?;

        let ops = diff::diff_all(desired_tables, self.client)?;

        if ops.is_empty() {
            return Ok(MigrationResult {
                operations: Vec::new(),
                sql_statements: Vec::new(),
                rows_affected: 0,
            });
        }

        let sql_stmts: Vec<String> = ops.iter().map(|op| op.to_sql()).collect();
        let op_descriptions: Vec<String> = ops.iter().map(|op| op.to_string()).collect();

        let mut total = 0u64;
        let mut tx = self.client.transaction()?;

        for sql in &sql_stmts {
            total += tx.execute(sql.as_str(), &[])?;
        }

        let name = format!("auto_{}", chrono_simple_timestamp());
        tx.execute(
            "INSERT INTO __rustorm_migrations (name) VALUES ($1)",
            &[&name],
        )?;
        tx.commit()?;

        Ok(MigrationResult {
            operations: op_descriptions,
            sql_statements: sql_stmts,
            rows_affected: total,
        })
    }

    /// Generate the SQL that *would* be executed by `auto_migrate`,
    /// without actually applying it. Useful for review or dry-run.
    pub fn preview_migration(
        &mut self,
        desired_tables: &[TableDef],
    ) -> OrmResult<MigrationResult> {
        let ops = diff::diff_all(desired_tables, self.client)?;

        let sql_stmts: Vec<String> = ops.iter().map(|op| op.to_sql()).collect();
        let op_descriptions: Vec<String> = ops.iter().map(|op| op.to_string()).collect();

        Ok(MigrationResult {
            operations: op_descriptions,
            sql_statements: sql_stmts,
            rows_affected: 0,
        })
    }

    /// Create all tables from scratch (ignores existing).
    /// Uses `CREATE TABLE IF NOT EXISTS`.
    pub fn ensure_tables(
        &mut self,
        desired_tables: &[TableDef],
    ) -> OrmResult<u64> {
        let mut total = 0u64;
        let mut tx = self.client.transaction()?;

        for table in desired_tables {
            let sql = table.to_create_sql();
            total += tx.execute(sql.as_str(), &[])?;
        }

        tx.commit()?;
        Ok(total)
    }

    /// Drop all specified tables.
    pub fn drop_tables(
        &mut self,
        table_names: &[&str],
    ) -> OrmResult<u64> {
        let mut total = 0u64;
        let mut tx = self.client.transaction()?;

        for name in table_names {
            let sql = format!("DROP TABLE IF EXISTS {} CASCADE", name);
            total += tx.execute(sql.as_str(), &[])?;
        }

        tx.commit()?;
        Ok(total)
    }
}

/// Result of a migration operation.
#[derive(Debug)]
pub struct MigrationResult {
    /// Human-readable descriptions of operations performed
    pub operations: Vec<String>,
    /// SQL statements that were (or would be) executed
    pub sql_statements: Vec<String>,
    /// Total rows affected
    pub rows_affected: u64,
}

impl MigrationResult {
    /// True if no operations were needed (database was already up to date).
    pub fn is_up_to_date(&self) -> bool {
        self.operations.is_empty()
    }
}

impl std::fmt::Display for MigrationResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_up_to_date() {
            write!(f, "Database is up to date. No migrations needed.")
        } else {
            writeln!(f, "Migration applied ({} operations):", self.operations.len())?;
            for op in &self.operations {
                writeln!(f, "  • {}", op)?;
            }
            write!(f, "Rows affected: {}", self.rows_affected)
        }
    }
}

/// Simple timestamp string without external crate dependency.
fn chrono_simple_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{}", secs)
}
