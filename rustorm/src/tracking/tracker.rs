use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::tracking::state::EntityState;

/// A pending change queued for execution on `save_changes()`.
///
/// Stores the pre-built SQL and owned parameter values so the
/// change can be executed later without needing the original entity.
pub(crate) struct PendingChange {
    #[allow(dead_code)]
    pub table_name: &'static str,
    pub state: EntityState,
    pub sql: String,
    pub params: Vec<Box<dyn postgres::types::ToSql + Sync + Send>>,
    pub has_row_version: bool,
}

/// Tracks pending entity changes for batch execution.
///
/// This is the core of the Unit of Work pattern — all add/update/remove
/// calls are queued here and executed together in a single transaction
/// when `save_changes()` is called.
pub struct ChangeTracker {
    pub(crate) pending: Vec<PendingChange>,
}

impl Default for ChangeTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangeTracker {
    pub fn new() -> Self {
        ChangeTracker {
            pending: Vec::new(),
        }
    }

    /// Queue an INSERT for the given entity.
    pub fn track_added<T: Entity>(&mut self, entity: &T) {
        let columns = T::insert_columns();
        let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("${}", i)).collect();

        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            T::table_name(),
            columns.join(", "),
            placeholders.join(", ")
        );

        let params = entity.insert_params_owned();

        self.pending.push(PendingChange {
            table_name: T::table_name(),
            state: EntityState::Added,
            sql,
            params,
            has_row_version: false,
        });
    }

    /// Queue an UPDATE for the given entity (identified by its primary key).
    /// Supports optimistic concurrency via `#[row_version]`.
    pub fn track_modified<T: Entity>(&mut self, entity: &T) {
        let columns = T::insert_columns();
        let rv_col = T::row_version_column();
        let all_params = entity.insert_params_owned();

        let mut set_clauses: Vec<String> = Vec::new();
        let mut params: Vec<Box<dyn postgres::types::ToSql + Sync + Send>> = Vec::new();
        let mut param_idx = 1usize;

        for (col, param) in columns.iter().zip(all_params) {
            if rv_col == Some(*col) {
                continue; // row_version handled separately
            }
            set_clauses.push(format!("{} = ${}", col, param_idx));
            params.push(param);
            param_idx += 1;
        }

        // Auto-increment row version in SQL
        if let Some(rv) = rv_col {
            set_clauses.push(format!("{} = {} + 1", rv, rv));
        }

        // WHERE pk = $N
        let mut where_parts = vec![format!("{} = ${}", T::primary_key(), param_idx)];
        params.push(entity.primary_key_value_owned());
        param_idx += 1;

        // AND row_version = $N (concurrency check)
        let has_rv = rv_col.is_some();
        if let Some(rv_col) = rv_col {
            if let Some(rv_val) = entity.row_version_value() {
                where_parts.push(format!("{} = ${}", rv_col, param_idx));
                params.push(rv_val);
            }
        }

        let sql = format!(
            "UPDATE {} SET {} WHERE {}",
            T::table_name(),
            set_clauses.join(", "),
            where_parts.join(" AND ")
        );

        self.pending.push(PendingChange {
            table_name: T::table_name(),
            state: EntityState::Modified,
            sql,
            params,
            has_row_version: has_rv,
        });
    }

    /// Queue a DELETE for the given entity (identified by its primary key).
    pub fn track_deleted<T: Entity>(&mut self, entity: &T) {
        let sql = format!(
            "DELETE FROM {} WHERE {} = $1",
            T::table_name(),
            T::primary_key()
        );

        let params = vec![entity.primary_key_value_owned()];

        self.pending.push(PendingChange {
            table_name: T::table_name(),
            state: EntityState::Deleted,
            sql,
            params,
            has_row_version: false,
        });
    }

    /// Queue a DELETE by primary key value.
    pub fn track_deleted_by_id<T, K>(&mut self, id: K)
    where
        T: Entity,
        K: postgres::types::ToSql + Sync + Send + 'static,
    {
        let sql = format!(
            "DELETE FROM {} WHERE {} = $1",
            T::table_name(),
            T::primary_key()
        );

        self.pending.push(PendingChange {
            table_name: T::table_name(),
            state: EntityState::Deleted,
            sql,
            params: vec![Box::new(id)],
            has_row_version: false,
        });
    }

    /// Execute all pending changes in a single transaction.
    /// Returns the total number of affected rows.
    /// Clears the pending list on success.
    pub(crate) fn flush(&mut self, client: &mut postgres::Client) -> OrmResult<u64> {
        if self.pending.is_empty() {
            return Ok(0);
        }

        let mut total = 0u64;
        let mut tx = client.transaction()?;

        for change in &self.pending {
            let param_refs: Vec<&(dyn postgres::types::ToSql + Sync)> = change
                .params
                .iter()
                .map(|p| p.as_ref() as &(dyn postgres::types::ToSql + Sync))
                .collect();
            let rows = tx.execute(&change.sql, &param_refs)?;

            // Concurrency check: row_version UPDATE affected 0 rows → conflict
            if change.has_row_version && change.state == EntityState::Modified && rows == 0 {
                return Err(OrmError::Concurrency(format!(
                    "Concurrency conflict on {}: row was modified by another process",
                    change.table_name
                )));
            }

            total += rows;
        }

        tx.commit()?;
        self.pending.clear();
        Ok(total)
    }

    /// Returns true if there are pending changes.
    pub fn has_changes(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Returns the number of pending changes.
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Discard all pending changes without executing them.
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Get a summary of pending changes by state.
    pub fn summary(&self) -> ChangeSummary {
        let mut added = 0usize;
        let mut modified = 0usize;
        let mut deleted = 0usize;

        for change in &self.pending {
            match change.state {
                EntityState::Added => added += 1,
                EntityState::Modified => modified += 1,
                EntityState::Deleted => deleted += 1,
                _ => {}
            }
        }

        ChangeSummary {
            added,
            modified,
            deleted,
        }
    }
}

/// Summary of pending changes in the tracker.
#[derive(Debug)]
pub struct ChangeSummary {
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
}

impl std::fmt::Display for ChangeSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Pending: {} added, {} modified, {} deleted",
            self.added, self.modified, self.deleted
        )
    }
}
