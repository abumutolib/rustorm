use postgres::{Client, NoTls};
use crate::entity::Entity;
use crate::dbset::DbSet;
use crate::config::DbConfig;
use crate::error::OrmResult;
use crate::tracking::tracker::ChangeTracker;

/// The central context for database operations — inspired by EF's `DbContext`.
///
/// Supports two usage patterns:
///
/// **Immediate mode** — via `set::<T>()`, operations execute instantly:
/// ```ignore
/// ctx.set::<User>().add(&user)?;   // executes INSERT right now
/// ctx.set::<User>().find(1)?;       // executes SELECT right now
/// ```
///
/// **Unit of Work mode** — via `add()` / `update()` / `remove()` + `save_changes()`:
/// ```ignore
/// ctx.add(&user1);                  // queued
/// ctx.add(&user2);                  // queued
/// ctx.update(&existing_user);       // queued
/// ctx.remove::<User>(5);            // queued
/// ctx.save_changes()?;              // executes all in one transaction
/// ```
pub struct DbContext {
    client: Client,
    tracker: ChangeTracker,
}

impl DbContext {
    /// Connect using an EF-style connection string.
    ///
    /// Format: `Server=localhost;Port=5432;Database=mydb;Username=postgres;Password=secret`
    pub fn connect(conn_str: &str) -> OrmResult<Self> {
        let config = DbConfig::from_connection_string(conn_str)?;
        let pg_str = config.to_postgres_string();
        let client = Client::connect(&pg_str, NoTls)?;
        Ok(DbContext {
            client,
            tracker: ChangeTracker::new(),
        })
    }

    /// Connect using a raw PostgreSQL `libpq` connection string.
    pub fn connect_raw(pg_conn_str: &str) -> OrmResult<Self> {
        let client = Client::connect(pg_conn_str, NoTls)?;
        Ok(DbContext {
            client,
            tracker: ChangeTracker::new(),
        })
    }

    /// Connect using a `DbConfig` instance.
    pub fn connect_with(config: &DbConfig) -> OrmResult<Self> {
        let pg_str = config.to_postgres_string();
        let client = Client::connect(&pg_str, NoTls)?;
        Ok(DbContext {
            client,
            tracker: ChangeTracker::new(),
        })
    }

    // ─── Immediate mode (DbSet) ─────────────────────────

    /// Get a `DbSet<T>` for the given entity type.
    ///
    /// Operations on `DbSet` execute **immediately** against the database.
    pub fn set<T: Entity>(&mut self) -> DbSet<'_, T> {
        DbSet::new(&mut self.client)
    }

    // ─── Unit of Work (Change Tracking) ────────────────

    /// Queue an entity for INSERT. Executes on `save_changes()`.
    pub fn add<T: Entity>(&mut self, entity: &T) {
        self.tracker.track_added(entity);
    }

    /// Queue an entity for UPDATE. Executes on `save_changes()`.
    pub fn update<T: Entity>(&mut self, entity: &T) {
        self.tracker.track_modified(entity);
    }

    /// Queue an entity for DELETE (by entity). Executes on `save_changes()`.
    pub fn remove_entity<T: Entity>(&mut self, entity: &T) {
        self.tracker.track_deleted(entity);
    }

    /// Queue a DELETE by primary key. Executes on `save_changes()`.
    pub fn remove<T: Entity>(&mut self, id: i32) {
        self.tracker.track_deleted_by_id::<T>(id);
    }

    /// Flush all pending changes to the database in a **single transaction**.
    ///
    /// - Added entities → INSERT
    /// - Modified entities → UPDATE
    /// - Deleted entities → DELETE
    ///
    /// Returns the total number of affected rows.
    /// Clears the change tracker on success.
    /// Rolls back on any error.
    pub fn save_changes(&mut self) -> OrmResult<u64> {
        self.tracker.flush(&mut self.client)
    }

    /// Returns `true` if there are pending (unsaved) changes.
    pub fn has_changes(&self) -> bool {
        self.tracker.has_changes()
    }

    /// Returns the number of pending changes.
    pub fn pending_count(&self) -> usize {
        self.tracker.pending_count()
    }

    /// Discard all pending changes without executing them.
    pub fn discard_changes(&mut self) {
        self.tracker.clear();
    }

    /// Get a summary of pending changes (added / modified / deleted counts).
    pub fn change_summary(&self) -> crate::tracking::tracker::ChangeSummary {
        self.tracker.summary()
    }

    // ─── Raw SQL ───────────────────────────────────

    /// Execute a raw SQL query and map results to entities.
    pub fn raw_query<T: Entity>(
        &mut self,
        sql: &str,
        params: &[&(dyn postgres::types::ToSql + Sync)],
    ) -> OrmResult<Vec<T>> {
        let rows = self.client.query(sql, params)?;
        Ok(rows.iter().map(T::from_row).collect())
    }

    /// Execute raw SQL (INSERT/UPDATE/DELETE) and return affected row count.
    pub fn raw_execute(
        &mut self,
        sql: &str,
        params: &[&(dyn postgres::types::ToSql + Sync)],
    ) -> OrmResult<u64> {
        let rows = self.client.execute(sql, params)?;
        Ok(rows)
    }

    /// Get a mutable reference to the underlying `postgres::Client`.
    pub fn client(&mut self) -> &mut Client {
        &mut self.client
    }
}