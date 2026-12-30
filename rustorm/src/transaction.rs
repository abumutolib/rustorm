//! Explicit transactions, savepoints and bounded retries.

use crate::driver::{DefaultClient, Driver, Param};
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::{trace_event, Scope};
use crate::DbSet;
use std::time::{Duration, Instant};

/// PostgreSQL isolation levels. (`READ UNCOMMITTED` behaves as `ReadCommitted` there.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationLevel {
    /// Each statement sees rows committed before that statement began.
    ReadCommitted,
    /// The whole transaction reads one snapshot; conflicting writes fail with
    /// `SerializationFailure`.
    RepeatableRead,
    /// Results equal some serial order; may fail with `SerializationFailure` at
    /// any statement including commit.
    Serializable,
}

/// Settings for one transaction. Timeouts use `SET LOCAL`, so they end with it.
#[derive(Debug, Clone, Default)]
pub struct TransactionOptions {
    isolation: Option<IsolationLevel>,
    read_only: bool,
    statement_timeout: Option<Duration>,
    lock_timeout: Option<Duration>,
    idle_timeout: Option<Duration>,
}

impl TransactionOptions {
    /// The server's default isolation, read-write, no timeouts.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn isolation(mut self, level: IsolationLevel) -> Self {
        self.isolation = Some(level);
        self
    }

    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Abort any statement that runs longer than this.
    pub fn statement_timeout(mut self, timeout: Duration) -> Self {
        self.statement_timeout = Some(timeout);
        self
    }

    /// Abort any statement that waits longer than this for a lock.
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = Some(timeout);
        self
    }

    /// Close the session if the transaction sits idle longer than this.
    pub fn idle_in_transaction_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = Some(timeout);
        self
    }

    fn begin_sql(&self) -> OrmResult<String> {
        let mut sql = String::from("BEGIN");
        if let Some(level) = self.isolation {
            sql.push_str(" ISOLATION LEVEL ");
            sql.push_str(match level {
                IsolationLevel::ReadCommitted => "READ COMMITTED",
                IsolationLevel::RepeatableRead => "REPEATABLE READ",
                IsolationLevel::Serializable => "SERIALIZABLE",
            });
        }
        if self.read_only {
            sql.push_str(" READ ONLY");
        }
        for (name, value) in [
            ("statement_timeout", self.statement_timeout),
            ("lock_timeout", self.lock_timeout),
            ("idle_in_transaction_session_timeout", self.idle_timeout),
        ] {
            if let Some(timeout) = value {
                sql.push_str(&format!("; SET LOCAL {name} = {}", timeout_ms(timeout)?));
            }
        }
        Ok(sql)
    }
}

/// Milliseconds as PostgreSQL accepts them. Zero would mean "no limit" there.
pub(crate) fn timeout_ms(timeout: Duration) -> OrmResult<i32> {
    if timeout.is_zero() {
        return Err(OrmError::Validation(
            "timeouts must be greater than zero".into(),
        ));
    }
    Ok(i32::try_from(timeout.as_millis())
        .unwrap_or(i32::MAX)
        .max(1))
}

/// Bounded retry with exponential backoff for whole transactions.
#[derive(Debug, Clone)]
pub struct RetryPolicy {
    max_attempts: u32,
    base_delay: Duration,
    max_delay: Duration,
}

impl RetryPolicy {
    /// At most `max_attempts` runs in total (minimum 1), waiting 10 ms to 1 s between them.
    pub fn new(max_attempts: u32) -> Self {
        RetryPolicy {
            max_attempts: max_attempts.max(1),
            base_delay: Duration::from_millis(10),
            max_delay: Duration::from_secs(1),
        }
    }

    /// First delay and upper bound; the delay doubles after every attempt.
    pub fn backoff(mut self, base: Duration, max: Duration) -> Self {
        self.base_delay = base;
        self.max_delay = max;
        self
    }

    /// Between half and all of the exponential step, so colliding callers spread out.
    fn delay(&self, attempt: u32) -> Duration {
        let step = self
            .base_delay
            .saturating_mul(2u32.saturating_pow(attempt - 1))
            .min(self.max_delay);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        step.mul_f64(0.5 + f64::from(nanos % 1000) / 2000.0)
    }

    /// The pause before the next attempt, or `None` when `error` is final.
    pub(crate) fn next(&self, attempt: u32, error: &OrmError) -> Option<Duration> {
        if !error.is_retryable_transaction() || attempt >= self.max_attempts {
            return None;
        }
        trace_event!(info, target: "rustorm::transaction", attempt, kind = ?error.kind(), "retrying transaction");
        Some(self.delay(attempt))
    }

    /// Count the attempts of one unit of work on the async provider.
    ///
    /// ```no_run
    /// # use rustorm::prelude::*;
    /// async fn count(db: &mut AsyncDbContext) -> OrmResult<u64> {
    ///     let options = TransactionOptions::new().isolation(IsolationLevel::Serializable);
    ///     let mut tx = db.begin_transaction_with(&options).await?;
    ///     let n = tx.raw_execute("UPDATE counters SET n = n + 1", &[]).await?;
    ///     tx.commit().await?;
    ///     Ok(n)
    /// }
    ///
    /// # async fn run(db: &mut AsyncDbContext) -> OrmResult<u64> {
    /// let mut attempts = RetryPolicy::new(5).attempts();
    /// loop {
    ///     match count(db).await {
    ///         Err(error) => attempts.retry(error).await?,
    ///         done => return done,
    ///     }
    /// }
    /// # }
    /// ```
    #[cfg(feature = "async")]
    pub fn attempts(self) -> Attempts {
        Attempts {
            policy: self,
            made: 0,
        }
    }
}

/// Decides after each failed attempt whether to run the whole transaction again.
///
/// A loop instead of a closure, because the compiler cannot prove that a future
/// taking an async closure over `&mut Transaction` is `Send`.
#[cfg(feature = "async")]
#[derive(Debug)]
pub struct Attempts {
    policy: RetryPolicy,
    made: u32,
}

#[cfg(feature = "async")]
impl Attempts {
    /// Wait before the next attempt, or return `error` when it is not a
    /// serialization failure or deadlock, or when the attempts are used up.
    pub async fn retry(&mut self, error: OrmError) -> OrmResult<()> {
        self.made += 1;
        match self.policy.next(self.made, &error) {
            Some(delay) => {
                tokio::time::sleep(delay).await;
                Ok(())
            }
            None => Err(error),
        }
    }
}

/// An open transaction or savepoint on one physical connection.
///
/// It mutably borrows its context, so nothing else can use the connection
/// meanwhile. Dropping it without [`commit`](Self::commit) rolls back — on an
/// early `?` return, a panic, or cancellation of the surrounding task.
pub struct Transaction<'a, C: Driver = DefaultClient> {
    client: &'a mut C,
    scope: Scope,
    open: bool,
    #[cfg_attr(not(feature = "tracing"), allow(dead_code))]
    started: Instant,
}

impl<'a, C: Driver> Transaction<'a, C> {
    /// BEGIN, or SAVEPOINT when `scope` is already inside a transaction.
    pub(crate) async fn begin(
        client: &'a mut C,
        mut scope: Scope,
        options: &TransactionOptions,
    ) -> OrmResult<Self> {
        scope.tx_depth += 1;
        let sql = match scope.tx_depth {
            1 => options.begin_sql()?,
            depth => format!("SAVEPOINT rustorm_{depth}"),
        };
        // Built before the first await: if BEGIN is cancelled, Drop still rolls back.
        let tx = Transaction {
            client,
            scope,
            open: true,
            started: Instant::now(),
        };
        tx.client.batch(&sql).await?;
        Ok(tx)
    }

    fn rollback_sql(&self) -> String {
        match self.scope.tx_depth {
            1 => "ROLLBACK".into(),
            depth => {
                format!("ROLLBACK TO SAVEPOINT rustorm_{depth}; RELEASE SAVEPOINT rustorm_{depth}")
            }
        }
    }

    pub(crate) async fn do_commit(mut self) -> OrmResult<()> {
        if self.scope.tx_depth > 1 {
            let sql = format!("RELEASE SAVEPOINT rustorm_{}", self.scope.tx_depth);
            self.client
                .batch(&sql)
                .await
                .map_err(|e| match OrmError::from_commit(e) {
                    // Only the outermost COMMIT can have an unknown outcome.
                    OrmError::UnknownCommitOutcome(Some(e)) => OrmError::Postgres(e),
                    other => other,
                })?;
            self.open = false;
            return Ok(());
        }
        // COMMIT of a failed transaction "succeeds" by rolling back. The leading
        // SELECT makes the server report that case as an error instead.
        let result = self.client.batch("SELECT 1; COMMIT").await;
        let result = result.map_err(OrmError::from_commit);
        // The block may still be open, so Drop sends ROLLBACK; otherwise that is a no-op.
        self.open = result.is_err();
        trace_event!(
            debug,
            target: "rustorm::transaction",
            duration_ms = self.started.elapsed().as_secs_f64() * 1000.0,
            committed = result.is_ok(),
            "transaction finished"
        );
        result
    }

    async fn do_rollback(mut self) -> OrmResult<()> {
        let sql = self.rollback_sql();
        self.client.batch(&sql).await?;
        self.open = false;
        Ok(())
    }

    pub(crate) fn parts(&mut self) -> (&mut C, &Scope) {
        (self.client, &self.scope)
    }

    /// A `DbSet` whose operations run inside this transaction.
    pub fn set<T: Entity>(&mut self) -> DbSet<'_, T, C> {
        DbSet::new(self.client, self.scope.clone())
    }

    /// The driver client, for features Rustorm does not cover. Do not send
    /// transaction control statements through it.
    pub fn client(&mut self) -> &mut C {
        self.client
    }

    async fn do_raw_query<T: Entity>(
        &mut self,
        sql: &str,
        params: &[Param<'_>],
    ) -> OrmResult<Vec<T>> {
        let rows = self
            .scope
            .query(self.client, "RAW", None, sql, params)
            .await?;
        rows.iter().map(T::try_from_row).collect()
    }

    async fn do_raw_execute(&mut self, sql: &str, params: &[Param<'_>]) -> OrmResult<u64> {
        let rows = self
            .scope
            .execute(self.client, "RAW", None, sql, params)
            .await?;
        Ok(rows.unwrap_or(0))
    }
}

impl<C: Driver> Drop for Transaction<'_, C> {
    fn drop(&mut self) {
        if self.open {
            let sql = self.rollback_sql();
            self.client.rollback_on_drop(&sql);
        }
    }
}

macro_rules! transaction_api {
    ($client:ty, [$($async:tt)?], $wait:ident) => {
        impl Transaction<'_, $client> {
            /// Make the changes permanent (for a savepoint: merge them into the outer
            /// transaction).
            ///
            /// * `TransactionAborted` — an earlier statement failed; nothing was persisted.
            /// * `UnknownCommitOutcome` — the connection broke during `COMMIT`; the
            ///   changes may or may not be persisted.
            /// * any other error — the transaction was rolled back.
            pub $($async)? fn commit(self) -> OrmResult<()> {
                crate::driver::$wait!(self.do_commit())
            }

            /// Undo everything since `begin_transaction` or `savepoint`.
            pub $($async)? fn rollback(self) -> OrmResult<()> {
                crate::driver::$wait!(self.do_rollback())
            }

            /// Start a nested scope that can be rolled back on its own.
            pub $($async)? fn savepoint(&mut self) -> OrmResult<Transaction<'_, $client>> {
                crate::driver::$wait!(Transaction::begin(
                    &mut *self.client,
                    self.scope.clone(),
                    &TransactionOptions::default(),
                ))
            }

            /// Execute **trusted** SQL and map the rows to entities.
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
        }
    };
}
crate::driver::for_each_provider!(transaction_api);
