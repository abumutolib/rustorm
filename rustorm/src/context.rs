use crate::config::DbConfig;
use crate::dbset::DbSet;
use crate::entity::Entity;
use crate::error::OrmResult;
use crate::interceptor::QueryInterceptor;
use crate::migration::migrator::{MigrationResult, Migrator};
use crate::migration::schema::TableDef;
use crate::seed::DbSeeder;
use crate::tracking::tracker::ChangeTracker;
use postgres::{Client, NoTls};
use std::collections::HashMap;
use std::sync::Arc;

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
    interceptors: Vec<Arc<dyn QueryInterceptor>>,
    global_filters: HashMap<String, Vec<String>>,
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
            interceptors: Vec::new(),
            global_filters: HashMap::new(),
        })
    }

    /// Connect using a raw PostgreSQL `libpq` connection string.
    pub fn connect_raw(pg_conn_str: &str) -> OrmResult<Self> {
        let client = Client::connect(pg_conn_str, NoTls)?;
        Ok(DbContext {
            client,
            tracker: ChangeTracker::new(),
            interceptors: Vec::new(),
            global_filters: HashMap::new(),
        })
    }

    /// Connect using a `DbConfig` instance.
    pub fn connect_with(config: &DbConfig) -> OrmResult<Self> {
        let pg_str = config.to_postgres_string();
        let client = Client::connect(&pg_str, NoTls)?;
        Ok(DbContext {
            client,
            tracker: ChangeTracker::new(),
            interceptors: Vec::new(),
            global_filters: HashMap::new(),
        })
    }

    /// Create a context from an existing `postgres::Client`.
    ///
    /// Useful when obtaining connections from a `ConnectionPool`:
    /// ```ignore
    /// let client = pool.take()?;
    /// let mut ctx = DbContext::from_client(client);
    /// ```
    pub fn from_client(client: Client) -> OrmResult<Self> {
        Ok(DbContext {
            client,
            tracker: ChangeTracker::new(),
            interceptors: Vec::new(),
            global_filters: HashMap::new(),
        })
    }

    // ─── Immediate mode (DbSet) ─────────────────────────

    /// Get a `DbSet<T>` for the given entity type.
    ///
    /// Operations on `DbSet` execute **immediately** against the database.
    /// Global filters and soft-delete filters are automatically applied.
    pub fn set<T: Entity>(&mut self) -> DbSet<'_, T> {
        let mut filters = self
            .global_filters
            .get(T::table_name())
            .cloned()
            .unwrap_or_default();

        // Automatically add soft-delete filter
        if let Some(col) = T::soft_delete_column() {
            filters.push(format!("{} = false", col));
        }

        let interceptors = self.interceptors.clone();
        DbSet::new(&mut self.client, filters, interceptors)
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
    pub fn remove<T, K>(&mut self, id: K)
    where
        T: Entity,
        K: postgres::types::ToSql + Sync + Send + 'static,
    {
        self.tracker.track_deleted_by_id::<T, K>(id);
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

    // ─── Migrations & Schema Management ─────────────────

    /// Auto-migrate the database to match the given entity table definitions.
    ///
    /// Compares the desired schema against the actual database schema and
    /// applies all necessary changes (CREATE, ALTER, DROP) in a single transaction.
    ///
    /// ```ignore
    /// let result = ctx.migrate(&[
    ///     User::table_def(),
    ///     Post::table_def(),
    /// ])?;
    /// println!("{}", result);
    /// ```
    pub fn migrate(&mut self, tables: &[TableDef]) -> OrmResult<MigrationResult> {
        let mut migrator = Migrator::new(&mut self.client);
        migrator.auto_migrate(tables)
    }

    /// Preview the migration SQL without applying it.
    ///
    /// Returns the operations and SQL that *would* be executed.
    pub fn migration_sql(&mut self, tables: &[TableDef]) -> OrmResult<MigrationResult> {
        let mut migrator = Migrator::new(&mut self.client);
        migrator.preview_migration(tables)
    }

    /// Ensure all tables exist (CREATE TABLE IF NOT EXISTS).
    ///
    /// Does not alter existing tables — only creates missing ones.
    pub fn ensure_created(&mut self, tables: &[TableDef]) -> OrmResult<u64> {
        let mut migrator = Migrator::new(&mut self.client);
        migrator.ensure_tables(tables)
    }

    /// Drop all specified tables (CASCADE).
    pub fn ensure_deleted(&mut self, table_names: &[&str]) -> OrmResult<u64> {
        let mut migrator = Migrator::new(&mut self.client);
        migrator.drop_tables(table_names)
    }

    /// Apply a named migration with explicit operations.
    ///
    /// If the migration was already applied, returns `Ok(0)`.
    pub fn apply_migration(
        &mut self,
        name: &str,
        ops: &[crate::migration::operations::MigrationOp],
    ) -> OrmResult<u64> {
        let mut migrator = Migrator::new(&mut self.client);
        migrator.apply(name, ops)
    }

    /// List all applied migration names.
    pub fn applied_migrations(&mut self) -> OrmResult<Vec<String>> {
        let mut migrator = Migrator::new(&mut self.client);
        migrator.applied_migrations()
    }

    /// Get a `Migrator` for advanced migration operations.
    pub fn migrator(&mut self) -> Migrator<'_> {
        Migrator::new(&mut self.client)
    }

    // ─── Interceptors & Logging ──────────────────────────

    /// Add a query interceptor (logger, auditor, etc.).
    ///
    /// Interceptors receive events before and after every query.
    ///
    /// ```ignore
    /// use std::sync::Arc;
    /// ctx.add_interceptor(Arc::new(PrintLogger));
    /// ctx.add_interceptor(Arc::new(SlowQueryLogger {
    ///     threshold: Duration::from_millis(100),
    /// }));
    /// ```
    pub fn add_interceptor(&mut self, interceptor: Arc<dyn QueryInterceptor>) {
        self.interceptors.push(interceptor);
    }

    /// Remove all interceptors.
    pub fn clear_interceptors(&mut self) {
        self.interceptors.clear();
    }

    // ─── Global Query Filters ────────────────────────────

    /// Add a global query filter for a specific entity type.
    ///
    /// The filter is a raw SQL condition that will be automatically
    /// appended to all queries for the given entity type.
    ///
    /// Useful for multi-tenancy, soft delete, or row-level security.
    ///
    /// ```ignore
    /// ctx.add_global_filter::<Post>("tenant_id = 1");
    /// ctx.add_global_filter::<Post>("status = 'published'");
    /// ```
    pub fn add_global_filter<T: Entity>(&mut self, condition: &str) {
        self.global_filters
            .entry(T::table_name().to_string())
            .or_default()
            .push(condition.to_string());
    }

    /// Remove all global filters for a specific entity type.
    pub fn clear_global_filters<T: Entity>(&mut self) {
        self.global_filters.remove(T::table_name());
    }

    /// Remove all global filters for all entity types.
    pub fn clear_all_global_filters(&mut self) {
        self.global_filters.clear();
    }

    // ─── Explicit Transactions ───────────────────────────

    /// Execute a closure within an explicit database transaction.
    ///
    /// The closure receives a raw `postgres::Transaction`.
    /// On success, the transaction is committed; on error, it rolls back.
    ///
    /// ```ignore
    /// ctx.transaction(|tx| {
    ///     tx.execute("INSERT INTO users (name) VALUES ($1)", &[&"Alice"])?;
    ///     tx.execute("INSERT INTO users (name) VALUES ($1)", &[&"Bob"])?;
    ///     Ok(())
    /// })?;
    /// ```
    pub fn transaction<F, R>(&mut self, f: F) -> OrmResult<R>
    where
        F: FnOnce(&mut postgres::Transaction<'_>) -> OrmResult<R>,
    {
        let mut tx = self.client.transaction()?;
        let result = f(&mut tx)?;
        tx.commit()?;
        Ok(result)
    }

    // ─── Seeding ─────────────────────────────────────────

    /// Seed the database using a `DbSeeder` implementation.
    ///
    /// ```ignore
    /// struct AppSeeder;
    /// impl DbSeeder for AppSeeder {
    ///     fn seed(ctx: &mut DbContext) -> OrmResult<()> {
    ///         ctx.set::<User>().add(&User { id: 0, name: "Admin".into() })?;
    ///         Ok(())
    ///     }
    /// }
    /// ctx.seed::<AppSeeder>()?;
    /// ```
    pub fn seed<S: DbSeeder>(&mut self) -> OrmResult<()> {
        S::seed(self)
    }
}
