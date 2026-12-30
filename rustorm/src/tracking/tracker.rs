use crate::driver::{Driver, OwnedParam};
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::Scope;
use crate::sql::{self, Op};
use crate::tracking::state::EntityState;
use crate::transaction::{Transaction, TransactionOptions};
use tokio_postgres::types::ToSql;

struct PendingChange {
    state: EntityState,
    op: OrmResult<Op>,
}

/// Tracks pending entity changes for batch execution (the Unit of Work).
///
/// Changes run in the order they were queued, in one transaction. Entity values
/// are captured when queued; later edits to the entity are not seen.
#[derive(Default)]
pub struct ChangeTracker {
    pending: Vec<PendingChange>,
    /// A commit of `pending` was started and its result never became known.
    in_doubt: bool,
}

impl ChangeTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, state: EntityState, op: OrmResult<Op>) {
        self.pending.push(PendingChange { state, op });
    }

    pub(crate) fn track_added<T: Entity>(&mut self, entity: &T) {
        self.push(EntityState::Added, sql::insert_op(entity));
    }

    pub(crate) fn track_modified<T: Entity>(&mut self, entity: &T, scope: &Scope) {
        let op = sql::update_op(entity, scope.global_filters::<T>());
        self.push(EntityState::Modified, op);
    }

    pub(crate) fn track_deleted<T: Entity>(&mut self, entity: &T, scope: &Scope) {
        let id = entity.primary_key_value_owned();
        let op = sql::delete_op(id, Some(entity), scope.global_filters::<T>());
        self.push(EntityState::Deleted, op);
    }

    pub(crate) fn track_deleted_by_id<T, K>(&mut self, id: K, scope: &Scope)
    where
        T: Entity,
        K: ToSql + Sync + Send + 'static,
    {
        let id: OwnedParam = Box::new(id);
        let op = sql::delete_op::<T>(id, None, scope.global_filters::<T>());
        self.push(EntityState::Deleted, op);
    }

    /// Execute all pending changes in one transaction and clear them on success.
    ///
    /// After a definite failure nothing was persisted and the changes stay
    /// queued. If the outcome is unknown the tracker refuses to run them again,
    /// because that could apply them twice.
    pub(crate) async fn flush<C: Driver>(
        &mut self,
        client: &mut C,
        scope: &Scope,
    ) -> OrmResult<u64> {
        if self.in_doubt {
            return Err(OrmError::UnknownCommitOutcome(None));
        }
        if self.pending.is_empty() {
            return Ok(0);
        }
        let mut ops = Vec::with_capacity(self.pending.len());
        for change in &self.pending {
            ops.push(change.op.as_ref().map_err(|e| match e {
                OrmError::Validation(m) => OrmError::Validation(m.clone()),
                other => OrmError::Validation(other.to_string()),
            })?);
        }
        let options = TransactionOptions::default();
        let mut tx = Transaction::begin(client, scope.clone(), &options).await?;
        let mut total = 0;
        for op in ops {
            let (client, scope) = tx.parts();
            total += scope.run(client, op).await?;
        }
        // Set before awaiting: if this future is dropped mid-commit it must stay set.
        self.in_doubt = true;
        let result = tx.do_commit().await;
        self.in_doubt = matches!(result, Err(OrmError::UnknownCommitOutcome(_)));
        result?;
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
        self.in_doubt = false;
    }

    /// Get a summary of pending changes by state.
    pub fn summary(&self) -> ChangeSummary {
        let count = |state| self.pending.iter().filter(|c| c.state == state).count();
        ChangeSummary {
            added: count(EntityState::Added),
            modified: count(EntityState::Modified),
            deleted: count(EntityState::Deleted),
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
