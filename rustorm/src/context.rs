use crate::config::DbConfig;
use crate::dbset::DbSet;
use crate::driver::{DefaultClient, Driver, Param};
use crate::entity::Entity;
use crate::error::OrmResult;
use crate::interceptor::{QueryInterceptor, Scope};
use crate::migration::migrator::{MigrationResult, Migrator};
use crate::migration::operations::MigrationOp;
use crate::migration::schema::TableDef;
use crate::pool::Lease;
#[cfg(feature = "sync")]
use crate::statements::{StatementCache, DEFAULT_CAPACITY};
use crate::tracking::tracker::{ChangeSummary, ChangeTracker};
#[cfg(feature = "sync")]
use crate::transaction::RetryPolicy;
use crate::transaction::{Transaction, TransactionOptions};
use std::sync::Arc;
use tokio_postgres::types::ToSql;

/// The central context for database operations — inspired by EF's `DbContext`.
///
/// Use it through the aliases [`DbContext`] (blocking) and `AsyncDbContext`
/// (native async). It owns one connection, or borrows one from a pool and
/// returns it on drop.
///
/// **Immediate mode** — `set::<T>()` operations execute instantly.
///
/// **Unit of Work** — `add()` / `update()` / `remove()` queue changes, and
/// `save_changes()` applies them in one transaction.
///
/// ```no_run
/// # use rustorm::prelude::*;
/// # #[derive(Entity)] struct User { #[primary_key] #[auto_increment] id: i32, name: String }
/// # #[cfg(feature = "sync")]
/// # fn run() -> OrmResult<()> {
/// let mut ctx = DbContext::connect("Server=localhost;Database=app;Username=app;Password=x")?;
/// ctx.set::<User>().add(&User { id: 0, name: "now".into() })?; // executes immediately
/// ctx.add(&User { id: 0, name: "later".into() });              // queued
/// ctx.remove::<User, _>(5);                                    // queued
/// ctx.save_changes()?;                                         // one transaction
/// # Ok(()) }
/// ```
pub struct Context<C: Driver = DefaultClient> {
    lease: Lease<C>,
    tracker: ChangeTracker,
    scope: Scope,
}

/// A [`Context`] on the blocking `postgres` driver.
///
/// Do not use it on an async runtime's worker threads: it blocks them, and the
/// driver panics when called from inside a Tokio task.
#[cfg(feature = "sync")]
pub type DbContext = Context<crate::driver::BlockingClient>;

/// A [`Context`] on the native async `tokio-postgres` driver.
#[cfg(feature = "async")]
pub type AsyncDbContext = Context<crate::driver::AsyncClient>;

impl<C: Driver> Context<C> {
    pub(crate) fn from_lease(
        lease: Lease<C>,
        interceptors: Vec<Arc<dyn QueryInterceptor>>,
    ) -> Self {
        Context {
            lease,
            tracker: ChangeTracker::new(),
            scope: Scope {
                interceptors: Arc::new(interceptors),
                ..Scope::default()
            },
        }
    }

    // ─── Immediate mode (DbSet) ─────────────────────────

    /// Get a `DbSet<T>`, whose operations execute **immediately**.
    /// Global filters and soft-delete filters are applied automatically.
    pub fn set<T: Entity>(&mut self) -> DbSet<'_, T, C> {
        DbSet::new(self.lease.client(), self.scope.clone())
    }

    // ─── Unit of Work (Change Tracking) ────────────────

    /// Queue an entity for INSERT. Executes on `save_changes()`.
    pub fn add<T: Entity>(&mut self, entity: &T) {
        self.tracker.track_added(entity);
    }

    /// Queue an entity for UPDATE. Executes on `save_changes()`.
    pub fn update<T: Entity>(&mut self, entity: &T) {
        self.tracker.track_modified(entity, &self.scope);
    }

    /// Queue an entity for DELETE, or for marking if it uses `#[soft_delete]`.
    /// With `#[row_version]`, a stale entity makes `save_changes()` fail.
    pub fn remove_entity<T: Entity>(&mut self, entity: &T) {
        self.tracker.track_deleted(entity, &self.scope);
    }

    /// Queue a DELETE by primary key. The row version, if any, is not checked.
    pub fn remove<T, K>(&mut self, id: K)
    where
        T: Entity,
        K: ToSql + Sync + Send + 'static,
    {
        self.tracker.track_deleted_by_id::<T, K>(id, &self.scope);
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
    pub fn change_summary(&self) -> ChangeSummary {
        self.tracker.summary()
    }

    /// The driver client, for features Rustorm does not cover.
    /// On the async provider, call `.client().raw()` for the `tokio_postgres::Client`.
    pub fn client(&mut self) -> &mut C {
        self.lease.client()
    }

    /// Get a `Migrator` for advanced migration operations.
    pub fn migrator(&mut self) -> Migrator<'_, C> {
        Migrator::new(self.lease.client())
    }

    // ─── Interceptors & Logging ──────────────────────────

    /// Add a query interceptor (logger, auditor, etc.).
    pub fn add_interceptor(&mut self, interceptor: Arc<dyn QueryInterceptor>) {
        Arc::make_mut(&mut self.scope.interceptors).push(interceptor);
    }

    /// Remove all interceptors.
    pub fn clear_interceptors(&mut self) {
        self.scope.interceptors = Arc::default();
    }

    // ─── Global Query Filters ────────────────────────────

    /// Add a global filter for an entity type, applied to every read and write
    /// of that type through this context, including related rows. It is not
    /// applied to inserts or raw SQL.
    ///
    /// The condition is **trusted SQL**: never build it from user input.
    ///
    /// ```no_run
    /// # use rustorm::prelude::*;
    /// # #[derive(Entity)] struct Post { #[primary_key] id: i32, tenant_id: i32 }
    /// # fn run(ctx: &mut Context) {
    /// ctx.add_global_filter::<Post>("tenant_id = 1");
    /// # }
    /// ```
    pub fn add_global_filter<T: Entity>(&mut self, condition: &str) {
        Arc::make_mut(&mut self.scope.filters)
            .entry(T::table_name().to_string())
            .or_default()
            .push(condition.to_string());
    }

    /// Remove all global filters for a specific entity type.
    pub fn clear_global_filters<T: Entity>(&mut self) {
        Arc::make_mut(&mut self.scope.filters).remove(T::table_name());
    }

    /// Remove all global filters for all entity types.
    pub fn clear_all_global_filters(&mut self) {
        self.scope.filters = Arc::default();
    }

    // ─── Shared implementation ───────────────────────────

    async fn do_save_changes(&mut self) -> OrmResult<u64> {
        self.tracker.flush(self.lease.client(), &self.scope).await
    }

    async fn do_raw_query<T: Entity>(
        &mut self,
        sql: &str,
        params: &[Param<'_>],
    ) -> OrmResult<Vec<T>> {
        let client = self.lease.client();
        let rows = self.scope.query(client, "RAW", None, sql, params).await?;
        rows.iter().map(T::try_from_row).collect()
    }

    async fn do_raw_execute(&mut self, sql: &str, params: &[Param<'_>]) -> OrmResult<u64> {
        let client = self.lease.client();
        let rows = self.scope.execute(client, "RAW", None, sql, params).await?;
        Ok(rows.unwrap_or(0))
    }

    async fn do_begin(&mut self, options: &TransactionOptions) -> OrmResult<Transaction<'_, C>> {
        Transaction::begin(self.lease.client(), self.scope.clone(), options).await
    }
}

macro_rules! context_api {
    ($client:ty, [$($async:tt)?], $wait:ident) => {
        impl Context<$client> {
            /// Apply all pending changes in a **single transaction**, in the order
            /// they were queued. Returns the total number of affected rows.
            ///
            /// * Success clears the pending changes.
            /// * A definite failure persists nothing and keeps them, so the call can
            ///   be repeated or the changes discarded.
            /// * After `UnknownCommitOutcome` (or cancellation during the commit)
            ///   every further call returns that error until `discard_changes()`:
            ///   check the database first, since repeating could write twice.
            pub $($async)? fn save_changes(&mut self) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_save_changes())
            }

            /// Execute a **trusted** SQL query and map the rows to entities.
            pub $($async)? fn raw_query<T: Entity>(
                &mut self,
                sql: &str,
                params: &[Param<'_>],
            ) -> OrmResult<Vec<T>> {
                crate::driver::$wait!(self.do_raw_query(sql, params))
            }

            /// Execute **trusted** SQL and return the number of affected rows.
            pub $($async)? fn raw_execute(
                &mut self,
                sql: &str,
                params: &[Param<'_>],
            ) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_raw_execute(sql, params))
            }

            /// Begin a transaction with the server's default settings.
            pub $($async)? fn begin_transaction(&mut self) -> OrmResult<Transaction<'_, $client>> {
                crate::driver::$wait!(self.do_begin(&TransactionOptions::default()))
            }

            /// Begin a transaction with explicit isolation, access mode and timeouts.
            pub $($async)? fn begin_transaction_with(
                &mut self,
                options: &TransactionOptions,
            ) -> OrmResult<Transaction<'_, $client>> {
                crate::driver::$wait!(self.do_begin(options))
            }

            // ─── Migrations & Schema Management ─────────────────

            /// Bring the database in line with the given table definitions.
            ///
            /// Creates tables; adds columns, foreign keys and a missing primary key;
            /// changes nullability and declared defaults. If the diff would drop or
            /// convert anything, or existing rows do not satisfy a new constraint,
            /// nothing is applied and an error says why. See
            /// [`Migrator::auto_migrate_destructive`].
            pub $($async)? fn migrate(&mut self, tables: &[TableDef]) -> OrmResult<MigrationResult> {
                crate::driver::$wait!(self.migrator().do_auto_migrate(tables, false))
            }

            /// Preview what `migrate` finds, without changing anything.
            pub $($async)? fn migration_sql(
                &mut self,
                tables: &[TableDef],
            ) -> OrmResult<MigrationResult> {
                crate::driver::$wait!(self.migrator().do_preview(tables))
            }

            /// Create missing tables; existing ones are not altered.
            pub $($async)? fn ensure_created(&mut self, tables: &[TableDef]) -> OrmResult<u64> {
                crate::driver::$wait!(self.migrator().do_ensure_tables(tables))
            }

            /// Drop these tables and their data. Fails, dropping nothing, if other
            /// objects depend on them.
            pub $($async)? fn ensure_deleted(&mut self, table_names: &[&str]) -> OrmResult<u64> {
                crate::driver::$wait!(self.migrator().do_drop_tables(table_names, false))
            }

            /// Apply a named migration once. Returns `Ok(0)` if it was already applied
            /// and an error if its operations have changed since. Raw SQL and
            /// destructive operations need [`Migrator::apply_destructive`].
            pub $($async)? fn apply_migration(
                &mut self,
                name: &str,
                ops: &[MigrationOp],
            ) -> OrmResult<u64> {
                crate::driver::$wait!(self.migrator().do_apply(name, ops, false))
            }

            /// List all applied migration names, oldest first.
            pub $($async)? fn applied_migrations(&mut self) -> OrmResult<Vec<String>> {
                crate::driver::$wait!(self.migrator().do_applied())
            }
        }
    };
}
crate::driver::for_each_provider!(context_api);

#[cfg(feature = "sync")]
impl DbContext {
    /// Connect using an EF-style connection string; see [`DbConfig`] for its keys.
    pub fn connect(conn_str: &str) -> OrmResult<Self> {
        Self::connect_with(&DbConfig::from_connection_string(conn_str)?)
    }

    /// Connect using a `libpq`-style string or `postgres://` URL.
    ///
    /// `sslmode=require` connects with full verification against the system
    /// roots (feature `tls-rustls`). Any other mode is plaintext.
    pub fn connect_raw(pg_conn_str: &str) -> OrmResult<Self> {
        let client = parse_raw(pg_conn_str)?.connect_sync()?;
        Ok(Self::from_lease(Lease::owned(client), Vec::new()))
    }

    /// Connect using a `DbConfig` instance.
    pub fn connect_with(config: &DbConfig) -> OrmResult<Self> {
        let client = config.target()?.connect_sync()?;
        Ok(Self::from_lease(Lease::owned(client), Vec::new()))
    }

    /// Create a context that owns an existing `postgres::Client`.
    pub fn from_client(client: postgres::Client) -> OrmResult<Self> {
        let client = crate::driver::BlockingClient {
            inner: client,
            statements: StatementCache::new(DEFAULT_CAPACITY, Arc::default()),
        };
        Ok(Self::from_lease(Lease::owned(client), Vec::new()))
    }

    /// Execute a closure within a transaction on the raw driver type.
    ///
    /// Commits on `Ok` and rolls back on `Err`. If a statement failed but the
    /// closure still returned `Ok`, the result is `TransactionAborted`. Prefer
    /// [`begin_transaction`](Self::begin_transaction), which offers `DbSet`s.
    pub fn transaction<F, R>(&mut self, f: F) -> OrmResult<R>
    where
        F: FnOnce(&mut postgres::Transaction<'_>) -> OrmResult<R>,
    {
        use crate::error::OrmError;
        let mut tx = self.lease.client().transaction()?;
        let result = f(&mut tx)?;
        // COMMIT of a failed transaction would silently roll back; this reports it.
        tx.batch_execute("SELECT 1")
            .map_err(|e| match OrmError::from_commit(e) {
                OrmError::UnknownCommitOutcome(Some(e)) => OrmError::Postgres(e),
                other => other,
            })?;
        tx.commit().map_err(OrmError::from_commit)?;
        Ok(result)
    }

    /// Run `f` in a transaction, repeating the **whole** closure when PostgreSQL
    /// reports a serialization failure or deadlock.
    ///
    /// Nothing else is retried; in particular `UnknownCommitOutcome` is returned
    /// as is. Side effects outside the database happen once per attempt.
    pub fn with_retry<R>(
        &mut self,
        options: &TransactionOptions,
        policy: &RetryPolicy,
        mut f: impl FnMut(&mut Transaction<'_>) -> OrmResult<R>,
    ) -> OrmResult<R> {
        for attempt in 1.. {
            let mut tx = self.begin_transaction_with(options)?;
            let error = match f(&mut tx) {
                Ok(value) => match tx.commit() {
                    Ok(()) => return Ok(value),
                    Err(e) => e,
                },
                Err(e) => {
                    drop(tx);
                    e
                }
            };
            match policy.next(attempt, &error) {
                Some(delay) => std::thread::sleep(delay),
                None => return Err(error),
            }
        }
        unreachable!("RetryPolicy::next ends the loop")
    }

    /// Seed the database using a `DbSeeder` implementation.
    pub fn seed<S: crate::seed::DbSeeder>(&mut self) -> OrmResult<()> {
        S::seed(self)
    }
}

#[cfg(feature = "async")]
impl AsyncDbContext {
    /// Connect using an EF-style connection string; see [`DbConfig`] for its keys.
    pub async fn connect(conn_str: &str) -> OrmResult<Self> {
        Self::connect_with(&DbConfig::from_connection_string(conn_str)?).await
    }

    /// Connect using a `DbConfig` instance. The connection is driven by a task on
    /// the current Tokio runtime, which ends when this context is dropped.
    ///
    /// If a query future is dropped, the query keeps running on the server and
    /// later operations wait for it. A pooled context does not have that problem.
    pub async fn connect_with(config: &DbConfig) -> OrmResult<Self> {
        let tasks = tokio_util::task::TaskTracker::new();
        let client = config.target()?.connect_async(&tasks).await?;
        Ok(Self::from_lease(Lease::owned(client), Vec::new()))
    }
}

#[cfg(feature = "sync")]
fn parse_raw(conn_str: &str) -> OrmResult<crate::config::Target> {
    use crate::config::{Connector, Target};
    // The driver's parse error may quote the input, so it is not passed on.
    let pg: tokio_postgres::Config = conn_str
        .parse()
        .map_err(|_| crate::error::OrmError::Config("invalid connection string".into()))?;
    let connector = if pg.get_ssl_mode() != tokio_postgres::config::SslMode::Require {
        Connector::Plain
    } else {
        #[cfg(feature = "tls-rustls")]
        let connector = Connector::Rustls(crate::tls::TlsConfig::system_roots()?.connector()?);
        #[cfg(not(feature = "tls-rustls"))]
        return Err(crate::error::OrmError::Config(
            "sslmode=require needs the `tls-rustls` feature".into(),
        ));
        #[cfg(feature = "tls-rustls")]
        connector
    };
    Ok(Target {
        connect_timeout: pg.get_connect_timeout().copied(),
        pg,
        connector,
        statement_cache: DEFAULT_CAPACITY,
        counters: Arc::default(),
        abandoned: Arc::default(),
    })
}
