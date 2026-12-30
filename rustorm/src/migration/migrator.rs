use super::diff;
use super::operations::{MigrationOp, MigrationRisk};
use super::schema::TableDef;
use crate::driver::{DefaultClient, Driver, Param};
use crate::error::{OrmError, OrmResult};
use crate::interceptor::Scope;
use crate::sql::quote_ident;
use crate::transaction::{timeout_ms, Transaction, TransactionOptions};
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Advisory lock shared by all Rustorm migration runners of one database ("rustorm" in ASCII).
const LOCK_KEY: i64 = 0x72_7573_746f_726d;

/// A versioned schema change.
#[derive(Debug, Clone)]
pub struct Migration {
    version: i64,
    name: String,
    up: Vec<MigrationOp>,
    down: Vec<MigrationOp>,
    transactional: bool,
    allow_destructive: bool,
    allow_raw_sql: bool,
}

impl Migration {
    /// Versions must be positive and define the order; a date such as `20250131_01` works well.
    pub fn new(version: i64, name: &str, up: Vec<MigrationOp>) -> Self {
        Migration {
            version,
            name: name.into(),
            up,
            down: Vec::new(),
            transactional: true,
            allow_destructive: false,
            allow_raw_sql: false,
        }
    }

    /// Operations that undo this migration, for [`Migrator::rollback_last`].
    pub fn down(mut self, ops: Vec<MigrationOp>) -> Self {
        self.down = ops;
        self
    }

    /// Permit operations that Rustorm knows to be [`MigrationRisk::Destructive`].
    pub fn allow_destructive(mut self) -> Self {
        self.allow_destructive = true;
        self
    }

    /// Permit [`MigrationOp::RawSql`], in both directions.
    ///
    /// Rustorm does not inspect raw SQL, so whoever adds this vouches that it was reviewed:
    /// it can drop anything. It does not cover the operations of `allow_destructive`.
    pub fn allow_raw_sql(mut self) -> Self {
        self.allow_raw_sql = true;
        self
    }

    fn authorizes(&self, op: &MigrationOp) -> bool {
        match op.risk() {
            _ if op.is_raw() => self.allow_raw_sql,
            MigrationRisk::Destructive => self.allow_destructive,
            _ => true,
        }
    }

    fn check_authorized(&self) -> OrmResult<()> {
        let refused: Vec<_> = self.up.iter().filter(|op| !self.authorizes(op)).collect();
        if refused.is_empty() {
            return Ok(());
        }
        let mut hints = Vec::new();
        if refused.iter().any(|op| op.is_raw()) {
            hints.push(
                "raw SQL is not inspected and may destroy data: confirm with allow_raw_sql()",
            );
        }
        if refused.iter().any(|op| !op.is_raw()) {
            hints.push("data would be lost: confirm with allow_destructive()");
        }
        Err(failure(format!(
            "migration {} {:?} is not authorized ({}); {}",
            self.version,
            self.name,
            list(&refused),
            hints.join("; ")
        )))
    }

    /// Run outside a transaction, as `CREATE INDEX CONCURRENTLY` requires.
    ///
    /// If an operation fails, earlier ones stay applied and the migration is not
    /// recorded, so write them to be repeatable. A failed concurrent index build
    /// leaves an invalid index behind: put `DROP INDEX CONCURRENTLY IF EXISTS` in
    /// front of it as an operation of its own, never `IF NOT EXISTS` on it.
    pub fn non_transactional(mut self) -> Self {
        self.transactional = false;
        self
    }

    /// The statements this migration executes, in order.
    pub fn sql(&self) -> OrmResult<Vec<String>> {
        self.up.iter().map(MigrationOp::try_to_sql).collect()
    }
}

/// Where a migration stands relative to the database.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MigrationState {
    Pending,
    /// When it was applied. `SystemTime` converts into the types of `time` and `chrono`.
    Applied(SystemTime),
    /// Applied, but its operations are different now.
    Changed,
    /// Recorded in the database but absent from the given list.
    Missing,
}

/// One line of [`Migrator::status`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStatus {
    pub version: i64,
    pub name: String,
    pub state: MigrationState,
}

/// One operation of a pending migration, as listed by [`Migrator::dry_run`].
///
/// `Display` marks raw SQL and hides literals; `sql` is complete and may hold secrets.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PlannedOperation {
    pub version: i64,
    /// The migration's name
    pub migration: String,
    pub description: String,
    pub sql: String,
    pub risk: MigrationRisk,
    /// SQL that Rustorm did not generate and cannot assess
    pub is_raw_sql: bool,
    /// `false` if `run` would refuse the migration because of this operation
    pub authorized: bool,
}

impl std::fmt::Display for PlannedOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {:?}: ", self.version, self.migration)?;
        if self.is_raw_sql {
            f.write_str("[RAW SQL, not inspected] ")?;
        } else {
            write!(f, "[{:?}] ", self.risk)?;
        }
        f.write_str(&self.description)?;
        if !self.authorized {
            f.write_str(" — NOT AUTHORIZED")?;
        }
        Ok(())
    }
}

/// Manages migration execution with a history tracking table.
///
/// Applied migrations are recorded in `__rustorm_migrations` with a checksum.
/// Every changing method except `drop_tables` holds a database-wide advisory lock, so concurrent
/// runners apply each migration exactly once. Rustorm never migrates by itself:
/// call this from a deployment step.
pub struct Migrator<'a, C: Driver = DefaultClient> {
    client: &'a mut C,
    lock_timeout: Duration,
}

struct Applied {
    version: Option<i64>,
    name: String,
    checksum: Option<String>,
    applied_at: SystemTime,
}

/// FNV-1a over the generated SQL. Detects accidental edits; it is not a security control.
fn checksum(sql: &[String]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in sql.iter().flat_map(|s| s.bytes().chain([0])) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a:{hash:016x}")
}

fn failure(message: String) -> OrmError {
    OrmError::Migration(message)
}

fn list(ops: &[&MigrationOp]) -> String {
    ops.iter()
        .map(|op| op.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

impl<'a, C: Driver> Migrator<'a, C> {
    pub(crate) fn new(client: &'a mut C) -> Self {
        Migrator {
            client,
            lock_timeout: Duration::from_secs(60),
        }
    }

    /// How long to wait for another migration runner (default 60 s); then the call
    /// fails with [`OrmError::MigrationLockTimeout`]. The same limit applies to each
    /// table lock, reported as the failure of the migration that needed it.
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = timeout;
        self
    }

    async fn begin(&mut self) -> OrmResult<Transaction<'_, C>> {
        let options = TransactionOptions::new().lock_timeout(self.lock_timeout);
        Transaction::begin(&mut *self.client, Scope::default(), &options).await
    }

    /// Take the session-level advisory lock.
    ///
    /// By polling, outside a transaction: a blocked `pg_advisory_lock` call or an open
    /// transaction holds a snapshot, for which `CREATE INDEX CONCURRENTLY` in the
    /// runner that owns the lock would wait, a deadlock.
    async fn lock_session(&mut self) -> OrmResult<()> {
        timeout_ms(self.lock_timeout)?;
        // A cancelled earlier call may have left the lock on this session. Going
        // through pg_locks avoids a server warning in the normal case.
        let stale = format!(
            "SELECT pg_advisory_unlock({LOCK_KEY}) FROM pg_locks
             WHERE locktype = 'advisory' AND pid = pg_backend_pid() AND objsubid = 1
               AND classid = {} AND objid = {}",
            LOCK_KEY >> 32,
            LOCK_KEY & 0xffff_ffff
        );
        self.client.batch(&stale).await?;
        let started = Instant::now();
        loop {
            let sql = "SELECT pg_try_advisory_lock($1)";
            let row = self.client.query(sql, &[&LOCK_KEY]).await?;
            if row.first().is_some_and(|r| r.get(0)) {
                return Ok(());
            }
            let left = self.lock_timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(OrmError::MigrationLockTimeout);
            }
            C::sleep(left.min(Duration::from_millis(100))).await;
        }
    }

    /// Begin a transaction that holds the lock until it ends.
    async fn begin_locked(&mut self) -> OrmResult<Transaction<'_, C>> {
        self.lock_session().await?;
        let mut tx = self.begin().await?;
        // Hand over from the session to the transaction without a gap.
        let sql = format!(
            "SELECT pg_advisory_xact_lock({LOCK_KEY}); SELECT pg_advisory_unlock({LOCK_KEY})"
        );
        tx.client().batch(&sql).await?;
        Ok(tx)
    }

    /// The caller holds the lock.
    async fn ensure_history(tx: &mut Transaction<'_, C>) -> OrmResult<()> {
        tx.client()
            .batch(
                "CREATE TABLE IF NOT EXISTS __rustorm_migrations (
                    id SERIAL PRIMARY KEY,
                    name VARCHAR(255) NOT NULL UNIQUE,
                    applied_at TIMESTAMP NOT NULL DEFAULT NOW()
                 );
                 ALTER TABLE __rustorm_migrations
                    ADD COLUMN IF NOT EXISTS version BIGINT UNIQUE,
                    ADD COLUMN IF NOT EXISTS checksum TEXT,
                    ADD COLUMN IF NOT EXISTS execution_time_ms BIGINT",
            )
            .await?;
        Ok(())
    }

    /// Read the history without creating or altering anything.
    async fn history(client: &mut C) -> OrmResult<Vec<Applied>> {
        let columns = client
            .query(
                "SELECT attname::text FROM pg_attribute
                 WHERE attrelid = to_regclass('__rustorm_migrations') AND attnum > 0",
                &[],
            )
            .await?;
        if columns.is_empty() {
            return Ok(Vec::new());
        }
        let upgraded = columns.iter().any(|r| r.get::<_, &str>(0) == "checksum");
        let extra = if upgraded {
            "version, checksum"
        } else {
            "NULL::bigint, NULL::text"
        };
        let sql = format!(
            "SELECT name, applied_at::timestamptz, {extra} FROM __rustorm_migrations ORDER BY id"
        );
        let mut applied = Vec::new();
        for row in client.query(&sql, &[]).await? {
            applied.push(Applied {
                name: row.try_get(0)?,
                applied_at: row.try_get(1)?,
                version: row.try_get(2)?,
                checksum: row.try_get(3)?,
            });
        }
        Ok(applied)
    }

    async fn record(
        client: &mut C,
        version: Option<i64>,
        name: &str,
        checksum: &str,
        started: Instant,
    ) -> OrmResult<()> {
        let ms = started.elapsed().as_millis() as i64;
        let params: [Param<'_>; 4] = [&version, &name, &checksum, &ms];
        client
            .execute(
                "INSERT INTO __rustorm_migrations (version, name, checksum, execution_time_ms)
                 VALUES ($1, $2, $3, $4)",
                &params,
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn do_applied(&mut self) -> OrmResult<Vec<String>> {
        let history = Self::history(self.client).await?;
        Ok(history.into_iter().map(|a| a.name).collect())
    }

    pub(crate) async fn do_apply(
        &mut self,
        name: &str,
        ops: &[MigrationOp],
        allow_destructive: bool,
    ) -> OrmResult<u64> {
        let sql: Vec<String> = ops
            .iter()
            .map(|op| op.try_to_sql())
            .collect::<Result<_, _>>()?;
        let sum = checksum(&sql);
        let mut tx = self.begin_locked().await?;
        Self::ensure_history(&mut tx).await?;
        let history = Self::history(tx.client()).await?;
        if let Some(applied) = history.iter().find(|a| a.name == name) {
            if applied.checksum.as_ref().is_some_and(|c| *c != sum) {
                return Err(failure(format!(
                    "migration {name:?} was changed after it was applied"
                )));
            }
            tx.do_commit().await?;
            return Ok(0);
        }
        let risky = |op: &&MigrationOp| op.risk() >= MigrationRisk::Destructive;
        let refused: Vec<_> = ops.iter().filter(risky).collect();
        if !refused.is_empty() && !allow_destructive {
            return Err(failure(format!(
                "migration {name:?} may lose data: {}. Raw SQL is not inspected and counts as \
                 destructive. Nothing was applied; confirm with Migrator::apply_destructive()",
                list(&refused)
            )));
        }
        let started = Instant::now();
        let mut total = 0;
        for statement in &sql {
            total += tx.client().execute(statement, &[]).await?;
        }
        Self::record(tx.client(), None, name, &sum, started).await?;
        tx.do_commit().await?;
        Ok(total)
    }

    pub(crate) async fn do_auto_migrate(
        &mut self,
        tables: &[TableDef],
        allow_destructive: bool,
    ) -> OrmResult<MigrationResult> {
        let mut tx = self.begin_locked().await?;
        Self::ensure_history(&mut tx).await?;
        let ops = diff::diff_tables(tables, tx.client()).await?;
        let mut result = MigrationResult::planned(&ops)?;
        if result.is_up_to_date() {
            tx.do_commit().await?;
            return Ok(result);
        }
        let risky: Vec<_> = ops
            .iter()
            .filter(|op| {
                (MigrationRisk::DataTransforming..MigrationRisk::Unsupported).contains(&op.risk())
            })
            .collect();
        if !risky.is_empty() && !allow_destructive {
            let adds = ops
                .iter()
                .any(|op| matches!(op, MigrationOp::AddColumn { .. }));
            let drops = risky
                .iter()
                .any(|op| matches!(op, MigrationOp::DropColumn { .. }));
            let hint = if adds && drops {
                " A column added next to a dropped one may be a rename: use \
                 MigrationOp::RenameColumn to keep its data."
            } else {
                ""
            };
            return Err(failure(format!(
                "refusing to lose or convert data implicitly: {}. Nothing was applied.{hint} \
                 Write an explicit migration, or call auto_migrate_destructive()",
                list(&risky)
            )));
        }
        let started = Instant::now();
        for sql in &result.sql_statements {
            result.rows_affected += tx.client().execute(sql, &[]).await?;
        }
        // Nanoseconds: two runs within one second must not collide on the unique name.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let name = format!("auto_{}_{:09}", now.as_secs(), now.subsec_nanos());
        Self::record(
            tx.client(),
            None,
            &name,
            &checksum(&result.sql_statements),
            started,
        )
        .await?;
        tx.do_commit().await?;
        Ok(result)
    }

    pub(crate) async fn do_preview(&mut self, tables: &[TableDef]) -> OrmResult<MigrationResult> {
        MigrationResult::planned(&diff::diff_tables(tables, self.client).await?)
    }

    pub(crate) async fn do_ensure_tables(&mut self, tables: &[TableDef]) -> OrmResult<u64> {
        // Locked, because concurrent CREATE TABLE IF NOT EXISTS can fail on catalog conflicts.
        let mut tx = self.begin_locked().await?;
        let mut total = 0;
        for table in tables {
            total += tx
                .client()
                .execute(&table.try_to_create_sql()?, &[])
                .await?;
        }
        tx.do_commit().await?;
        Ok(total)
    }

    pub(crate) async fn do_drop_tables(&mut self, names: &[&str], cascade: bool) -> OrmResult<u64> {
        if names.is_empty() {
            return Ok(0);
        }
        // One statement: tables that reference each other can go together.
        let tables: Vec<String> = names
            .iter()
            .map(|n| quote_ident(n))
            .collect::<Result<_, _>>()?;
        let mode = if cascade { " CASCADE" } else { "" };
        let sql = format!("DROP TABLE IF EXISTS {}{mode}", tables.join(", "));
        Ok(self.client.execute(&sql, &[]).await?)
    }

    /// Check the list itself, then compare it with the history. Returns what is pending.
    fn plan<'m>(
        migrations: &'m [Migration],
        history: &[Applied],
    ) -> OrmResult<Vec<(&'m Migration, Vec<String>)>> {
        let mut names = HashMap::new();
        let mut previous = 0;
        for m in migrations {
            if m.version <= previous {
                return Err(failure(format!(
                    "migration versions must be positive, unique and ascending; found {} after {previous}",
                    m.version
                )));
            }
            previous = m.version;
            if let Some(other) = names.insert(m.name.as_str(), m.version) {
                return Err(failure(format!(
                    "migrations {other} and {} share the name {:?}",
                    m.version, m.name
                )));
            }
        }
        let latest = history.iter().filter_map(|a| a.version).max().unwrap_or(0);
        let mut pending = Vec::new();
        for m in migrations {
            let sql = m.sql()?;
            if let Some(applied) = history.iter().find(|a| a.version == Some(m.version)) {
                if applied.checksum.as_deref() != Some(checksum(&sql).as_str()) {
                    return Err(failure(format!(
                        "migration {} {:?} was changed after it was applied",
                        m.version, m.name
                    )));
                }
                continue;
            }
            if m.version < latest {
                return Err(failure(format!(
                    "migration {} {:?} is older than the latest applied version {latest}",
                    m.version, m.name
                )));
            }
            pending.push((m, sql));
        }
        Ok(pending)
    }

    /// What is pending, provided that every operation of it is permitted.
    fn authorized_plan<'m>(
        migrations: &'m [Migration],
        history: &[Applied],
    ) -> OrmResult<Vec<(&'m Migration, Vec<String>)>> {
        let pending = Self::plan(migrations, history)?;
        pending.iter().try_for_each(|(m, _)| m.check_authorized())?;
        Ok(pending)
    }

    async fn do_dry_run(&mut self, migrations: &[Migration]) -> OrmResult<Vec<PlannedOperation>> {
        let history = Self::history(self.client).await?;
        let mut planned = Vec::new();
        for (m, sql) in Self::plan(migrations, &history)? {
            for (op, sql) in m.up.iter().zip(sql) {
                planned.push(PlannedOperation {
                    version: m.version,
                    migration: m.name.clone(),
                    description: op.to_string(),
                    sql,
                    risk: op.risk(),
                    is_raw_sql: op.is_raw(),
                    authorized: m.authorizes(op),
                });
            }
        }
        Ok(planned)
    }

    async fn do_run(&mut self, migrations: &[Migration]) -> OrmResult<Vec<i64>> {
        if let Some(done) = self.run_transactional(migrations).await? {
            return Ok(done);
        }
        // Non-transactional steps need a session lock that outlives transactions.
        self.lock_session().await?;
        let set = format!("SET lock_timeout = {}", timeout_ms(self.lock_timeout)?);
        let result = match self.client.batch(&set).await {
            Ok(()) => self.run_in_session(migrations).await,
            Err(e) => Err(e.into()),
        };
        let release = format!("SELECT pg_advisory_unlock({LOCK_KEY}); RESET lock_timeout");
        let released = self.client.batch(&release).await;
        let versions = result?;
        released?;
        Ok(versions)
    }

    /// All pending migrations commit together or not at all. `None` if one of the
    /// pending ones cannot run in a transaction; nothing was applied then.
    async fn run_transactional(&mut self, migrations: &[Migration]) -> OrmResult<Option<Vec<i64>>> {
        let mut tx = self.begin_locked().await?;
        Self::ensure_history(&mut tx).await?;
        let history = Self::history(tx.client()).await?;
        let pending = Self::authorized_plan(migrations, &history)?;
        if pending.iter().any(|(m, _)| !m.transactional) {
            return Ok(None);
        }
        let mut done = Vec::new();
        for (migration, sql) in &pending {
            Self::apply_one(tx.client(), migration, sql).await?;
            done.push(migration.version);
        }
        tx.do_commit().await?;
        Ok(Some(done))
    }

    /// Each migration commits on its own; the session already holds the lock.
    async fn run_in_session(&mut self, migrations: &[Migration]) -> OrmResult<Vec<i64>> {
        let mut tx = self.begin().await?;
        Self::ensure_history(&mut tx).await?;
        tx.do_commit().await?;
        let history = Self::history(self.client).await?;
        let mut done = Vec::new();
        for (migration, sql) in Self::authorized_plan(migrations, &history)? {
            if migration.transactional {
                let mut tx = self.begin().await?;
                Self::apply_one(tx.client(), migration, &sql).await?;
                tx.do_commit().await?;
            } else {
                Self::apply_one(self.client, migration, &sql).await?;
            }
            done.push(migration.version);
        }
        Ok(done)
    }

    async fn apply_one(client: &mut C, migration: &Migration, sql: &[String]) -> OrmResult<()> {
        let started = Instant::now();
        for (i, statement) in sql.iter().enumerate() {
            client.batch(statement).await.map_err(|e| {
                let state = if migration.transactional {
                    "it was rolled back"
                } else {
                    "earlier operations of it remain applied"
                };
                failure(format!(
                    "migration {} {:?} failed at operation {} ({}); {state}: {}",
                    migration.version,
                    migration.name,
                    i + 1,
                    migration.up[i],
                    OrmError::from(e)
                ))
            })?;
        }
        Self::record(
            client,
            Some(migration.version),
            &migration.name,
            &checksum(sql),
            started,
        )
        .await
    }

    async fn do_status(&mut self, migrations: &[Migration]) -> OrmResult<Vec<MigrationStatus>> {
        let history = Self::history(self.client).await?;
        let mut status = Vec::new();
        for m in migrations {
            let state = match history.iter().find(|a| a.version == Some(m.version)) {
                None => MigrationState::Pending,
                Some(a) if a.checksum.as_deref() != Some(checksum(&m.sql()?).as_str()) => {
                    MigrationState::Changed
                }
                Some(a) => MigrationState::Applied(a.applied_at),
            };
            status.push(MigrationStatus {
                version: m.version,
                name: m.name.clone(),
                state,
            });
        }
        for applied in history {
            if let Some(version) = applied.version {
                if !migrations.iter().any(|m| m.version == version) {
                    status.push(MigrationStatus {
                        version,
                        name: applied.name,
                        state: MigrationState::Missing,
                    });
                }
            }
        }
        status.sort_by_key(|s| s.version);
        Ok(status)
    }

    async fn do_rollback_last(&mut self, migrations: &[Migration]) -> OrmResult<Option<i64>> {
        let mut tx = self.begin_locked().await?;
        Self::ensure_history(&mut tx).await?;
        let history = Self::history(tx.client()).await?;
        let Some(version) = history.iter().filter_map(|a| a.version).max() else {
            return Ok(None);
        };
        let migration = migrations
            .iter()
            .find(|m| m.version == version)
            .ok_or_else(|| failure(format!("applied migration {version} is not in the list")))?;
        if migration.down.is_empty() {
            return Err(failure(format!(
                "migration {version} {:?} defines no down() operations",
                migration.name
            )));
        }
        if migration.down.iter().any(MigrationOp::is_raw) && !migration.allow_raw_sql {
            return Err(failure(format!(
                "down() of migration {version} {:?} contains raw SQL: confirm with allow_raw_sql()",
                migration.name
            )));
        }
        for op in &migration.down {
            tx.client().batch(&op.try_to_sql()?).await?;
        }
        tx.client()
            .execute(
                "DELETE FROM __rustorm_migrations WHERE version = $1",
                &[&version],
            )
            .await?;
        tx.do_commit().await?;
        Ok(Some(version))
    }
}

macro_rules! migrator_api {
    ($client:ty, [$($async:tt)?], $wait:ident) => {
        impl Migrator<'_, $client> {
            /// Apply all pending migrations in order and return their versions.
            ///
            /// If every pending migration is transactional they commit together: a failure
            /// leaves the schema untouched. Nothing runs if an applied migration was
            /// changed, a version is out of order, or a destructive one is unconfirmed.
            pub $($async)? fn run(&mut self, migrations: &[Migration]) -> OrmResult<Vec<i64>> {
                crate::driver::$wait!(self.do_run(migrations))
            }

            /// Compare the given migrations with the history. Read-only.
            pub $($async)? fn status(
                &mut self,
                migrations: &[Migration],
            ) -> OrmResult<Vec<MigrationStatus>> {
                crate::driver::$wait!(self.do_status(migrations))
            }

            /// List what `run` would execute, marking raw SQL and unauthorized operations.
            /// Read-only.
            pub $($async)? fn dry_run(
                &mut self,
                migrations: &[Migration],
            ) -> OrmResult<Vec<PlannedOperation>> {
                crate::driver::$wait!(self.do_dry_run(migrations))
            }

            /// Undo the most recent versioned migration with its `down()` operations.
            /// Returns its version, or `None` if there was nothing to undo. Calling this
            /// confirms destructive operations; raw SQL also needs `allow_raw_sql`.
            pub $($async)? fn rollback_last(
                &mut self,
                migrations: &[Migration],
            ) -> OrmResult<Option<i64>> {
                crate::driver::$wait!(self.do_rollback_last(migrations))
            }

            /// Check if a named migration has already been applied.
            pub $($async)? fn is_applied(&mut self, name: &str) -> OrmResult<bool> {
                Ok(crate::driver::$wait!(self.do_applied())?.iter().any(|n| n == name))
            }

            /// List all applied migrations, oldest first.
            pub $($async)? fn applied_migrations(&mut self) -> OrmResult<Vec<String>> {
                crate::driver::$wait!(self.do_applied())
            }

            /// Apply a named list of operations once, in one transaction.
            ///
            /// Returns `Ok(0)` if it was already applied, and an error if it was
            /// applied with different operations, or if it contains raw SQL or a
            /// destructive operation; see `apply_destructive`.
            pub $($async)? fn apply(&mut self, name: &str, ops: &[MigrationOp]) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_apply(name, ops, false))
            }

            /// Like `apply`, and permits raw SQL and destructive operations.
            pub $($async)? fn apply_destructive(
                &mut self,
                name: &str,
                ops: &[MigrationOp],
            ) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_apply(name, ops, true))
            }

            /// Bring the schema in line with `tables` without losing or converting data;
            /// otherwise nothing is applied and an error lists the obstacles.
            pub $($async)? fn auto_migrate(
                &mut self,
                tables: &[TableDef],
            ) -> OrmResult<MigrationResult> {
                crate::driver::$wait!(self.do_auto_migrate(tables, false))
            }

            /// Like `auto_migrate`, but also drops and converts columns. **Data in columns
            /// that are not in `tables` is lost**; review `preview_migration` first.
            pub $($async)? fn auto_migrate_destructive(
                &mut self,
                tables: &[TableDef],
            ) -> OrmResult<MigrationResult> {
                crate::driver::$wait!(self.do_auto_migrate(tables, true))
            }

            /// The operations `auto_migrate_destructive` would perform. Read-only.
            pub $($async)? fn preview_migration(
                &mut self,
                tables: &[TableDef],
            ) -> OrmResult<MigrationResult> {
                crate::driver::$wait!(self.do_preview(tables))
            }

            /// Create missing tables; existing ones are not altered.
            pub $($async)? fn ensure_tables(&mut self, tables: &[TableDef]) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_ensure_tables(tables))
            }

            /// Drop these tables. Fails, dropping nothing, if other objects depend on them.
            pub $($async)? fn drop_tables(&mut self, table_names: &[&str]) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_drop_tables(table_names, false))
            }

            /// Drop these tables **and** everything that depends on them, such as views
            /// and foreign keys of other tables.
            pub $($async)? fn drop_tables_cascade(&mut self, table_names: &[&str]) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_drop_tables(table_names, true))
            }
        }
    };
}
crate::driver::for_each_provider!(migrator_api);

/// Result of a migration operation.
#[derive(Debug, Default)]
pub struct MigrationResult {
    /// Human-readable descriptions of operations performed
    pub operations: Vec<String>,
    /// SQL statements that were (or would be) executed
    pub sql_statements: Vec<String>,
    /// Total rows affected
    pub rows_affected: u64,
    /// The highest risk among the operations; `None` if there are none
    pub risk: Option<MigrationRisk>,
    /// Differences that Rustorm detected but does not resolve, such as a composite
    /// primary key. They do not stop the other operations.
    pub unsupported: Vec<String>,
}

impl MigrationResult {
    fn planned(ops: &[MigrationOp]) -> OrmResult<Self> {
        let (unsupported, ops): (Vec<_>, Vec<_>) = ops
            .iter()
            .partition(|op| op.risk() == MigrationRisk::Unsupported);
        Ok(MigrationResult {
            unsupported: unsupported.iter().map(|op| op.to_string()).collect(),
            operations: ops.iter().map(|op| op.to_string()).collect(),
            sql_statements: ops
                .iter()
                .map(|op| op.try_to_sql())
                .collect::<Result<_, _>>()?,
            rows_affected: 0,
            risk: ops.iter().map(|op| op.risk()).max(),
        })
    }

    /// True if no operations were needed; `unsupported` may still list differences.
    pub fn is_up_to_date(&self) -> bool {
        self.operations.is_empty()
    }
}

impl std::fmt::Display for MigrationResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for difference in &self.unsupported {
            writeln!(f, "  ! {difference}: needs a hand-written migration")?;
        }
        if self.is_up_to_date() {
            return write!(f, "Database is up to date. No migrations needed.");
        }
        writeln!(f, "Migration ({} operations):", self.operations.len())?;
        for op in &self.operations {
            writeln!(f, "  • {op}")?;
        }
        write!(f, "Rows affected: {}", self.rows_affected)
    }
}
