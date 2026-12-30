use crate::driver::{Driver, OwnedParam, Param};
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::sql::{quote_ident, redact_sql, Op};
use crate::statements::{self, Reply};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_postgres::Row;

/// Event describing a query execution.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct QueryEvent<'a> {
    /// The SQL being executed. Generated SQL holds placeholders only, but raw SQL
    /// and global filters may contain literals: apply
    /// [`redact_sql`] before logging.
    pub sql: &'a str,
    /// `SELECT`, `INSERT`, `UPDATE`, `DELETE` or `RAW`
    pub operation: &'static str,
    /// The entity's table, when known
    pub table: Option<&'static str>,
    /// Number of parameters
    pub param_count: usize,
    /// Execution duration (set in after_query)
    pub duration: Option<Duration>,
    /// Rows affected (set in after_query)
    pub rows_affected: Option<u64>,
}

/// Trait for intercepting database queries.
///
/// Implement this to add logging, auditing or metrics.
/// Similar to EF Core's `DbCommandInterceptor`. Every entity operation, unit of
/// work and raw query passes through it; migrations and transaction control
/// statements do not.
///
/// ```
/// use rustorm::prelude::*;
/// struct MyInterceptor;
/// impl QueryInterceptor for MyInterceptor {
///     fn before_query(&self, event: &QueryEvent) -> bool {
///         println!("{} on {:?}", event.operation, event.table);
///         true // return false to suppress execution
///     }
/// }
/// ```
pub trait QueryInterceptor: Send + Sync {
    /// Called before a query executes. Return `false` to suppress execution;
    /// the operation then succeeds with no rows.
    fn before_query(&self, _event: &QueryEvent) -> bool {
        true
    }

    /// Called after a query executes successfully.
    fn after_query(&self, _event: &QueryEvent) {}

    /// Called when a query fails. `error` is the redacted description that
    /// [`OrmError`] displays.
    fn on_error(&self, _sql: &str, _error: &str) {}
}

/// A query logger that prints all SQL to stderr, with literals redacted.
pub struct PrintLogger;

impl QueryInterceptor for PrintLogger {
    fn before_query(&self, event: &QueryEvent) -> bool {
        eprintln!(
            "[SQL] Executing: {} (params: {})",
            redact_sql(event.sql),
            event.param_count
        );
        true
    }

    fn after_query(&self, event: &QueryEvent) {
        if let Some(duration) = event.duration {
            eprintln!(
                "[SQL] Completed in {:.2}ms | rows: {}",
                duration.as_secs_f64() * 1000.0,
                event.rows_affected.unwrap_or(0)
            );
        }
    }

    fn on_error(&self, sql: &str, error: &str) {
        eprintln!("[SQL ERROR] {}\n  Query: {}", error, redact_sql(sql));
    }
}

/// A logger that only reports queries exceeding a duration threshold.
pub struct SlowQueryLogger {
    pub threshold: Duration,
}

impl QueryInterceptor for SlowQueryLogger {
    fn after_query(&self, event: &QueryEvent) {
        if let Some(duration) = event.duration {
            if duration >= self.threshold {
                eprintln!(
                    "[SLOW QUERY] {:.2}ms | {}",
                    duration.as_secs_f64() * 1000.0,
                    redact_sql(event.sql)
                );
            }
        }
    }
}

/// Emits `tracing` events under the `rustorm::query` target.
///
/// Successful queries are `DEBUG`; slow and failed ones are `WARN`. Fields are
/// low-cardinality (operation, table, duration, rows): SQL text and parameters
/// are never recorded. The application owns the subscriber.
#[cfg(feature = "tracing")]
pub struct TracingInterceptor {
    pub slow_threshold: Duration,
}

#[cfg(feature = "tracing")]
impl QueryInterceptor for TracingInterceptor {
    fn after_query(&self, event: &QueryEvent) {
        let duration = event.duration.unwrap_or_default();
        let duration_ms = duration.as_secs_f64() * 1000.0;
        let (operation, table) = (event.operation, event.table.unwrap_or(""));
        let rows = event.rows_affected.unwrap_or(0);
        if duration >= self.slow_threshold {
            tracing::warn!(target: "rustorm::query", operation, table, duration_ms, rows, "slow query");
        } else {
            tracing::debug!(target: "rustorm::query", operation, table, duration_ms, rows, "query");
        }
    }

    fn on_error(&self, _sql: &str, error: &str) {
        tracing::warn!(target: "rustorm::query", error, "query failed");
    }
}

/// A `tracing` event that compiles to nothing without the feature.
macro_rules! trace_event {
    ($level:ident, $($rest:tt)*) => {
        #[cfg(feature = "tracing")]
        tracing::$level!($($rest)*);
    };
}
pub(crate) use trace_event;

// ─── Execution shared by every ORM entry point ──────────────────

/// What a context hands down to the sets, builders and transactions it creates.
#[derive(Clone, Default)]
pub(crate) struct Scope {
    pub interceptors: Arc<Vec<Arc<dyn QueryInterceptor>>>,
    pub filters: Arc<HashMap<String, Vec<String>>>,
    pub include_deleted: bool,
    /// 0 outside a transaction, 1 inside one, more inside savepoints.
    pub tx_depth: u32,
}

impl Scope {
    /// User-defined global filters for `T`, applied to reads and writes alike.
    pub fn global_filters<T: Entity>(&self) -> &[String] {
        self.filters.get(T::table_name()).map_or(&[], Vec::as_slice)
    }

    /// Everything a read of `T` must satisfy, including the soft-delete filter.
    pub fn read_filters<T: Entity>(&self) -> OrmResult<Vec<String>> {
        let mut filters = self.global_filters::<T>().to_vec();
        if let (Some(column), false) = (T::soft_delete_column(), self.include_deleted) {
            filters.push(format!("{} = false", quote_ident(column)?));
        }
        Ok(filters)
    }

    fn before(&self, event: &QueryEvent) -> bool {
        self.interceptors.iter().all(|i| i.before_query(event))
    }

    fn after(&self, event: QueryEvent, started: Instant, rows: Result<u64, &OrmError>) {
        if self.interceptors.is_empty() {
            return;
        }
        match rows {
            Ok(rows) => {
                let event = QueryEvent {
                    duration: Some(started.elapsed()),
                    rows_affected: Some(rows),
                    ..event
                };
                self.interceptors.iter().for_each(|i| i.after_query(&event));
            }
            Err(error) => {
                let error = error.to_string();
                self.interceptors
                    .iter()
                    .for_each(|i| i.on_error(event.sql, &error));
            }
        }
    }

    /// Run a statement that returns rows; empty if an interceptor suppressed it.
    pub async fn query<C: Driver>(
        &self,
        client: &mut C,
        operation: &'static str,
        table: Option<&'static str>,
        sql: &str,
        params: &[Param<'_>],
    ) -> OrmResult<Vec<Row>> {
        let event = new_event(operation, table, sql, params.len());
        if !self.before(&event) {
            return Ok(Vec::new());
        }
        let started = Instant::now();
        let result = if cacheable(operation, params) {
            match statements::run(client, sql, params, true).await {
                Ok(Reply::Rows(rows)) => Ok(rows),
                Ok(Reply::Count(_)) => Ok(Vec::new()),
                Err(e) => Err(e.into()),
            }
        } else {
            client.query(sql, params).await.map_err(OrmError::from)
        };
        self.after(event, started, result.as_ref().map(|r| r.len() as u64));
        result
    }

    /// Run a statement; `None` if an interceptor suppressed it.
    pub async fn execute<C: Driver>(
        &self,
        client: &mut C,
        operation: &'static str,
        table: Option<&'static str>,
        sql: &str,
        params: &[Param<'_>],
    ) -> OrmResult<Option<u64>> {
        let event = new_event(operation, table, sql, params.len());
        if !self.before(&event) {
            return Ok(None);
        }
        let started = Instant::now();
        let result = if cacheable(operation, params) {
            match statements::run(client, sql, params, false).await {
                Ok(Reply::Count(rows)) => Ok(rows),
                Ok(Reply::Rows(rows)) => Ok(rows.len() as u64),
                Err(e) => Err(e.into()),
            }
        } else {
            client.execute(sql, params).await.map_err(OrmError::from)
        };
        self.after(event, started, result.as_ref().map(|r| *r));
        result.map(Some)
    }

    /// Run a prepared write and turn a lost row version into a conflict.
    pub async fn run<C: Driver>(&self, client: &mut C, op: &Op) -> OrmResult<u64> {
        let params = param_refs(&op.params);
        let rows = self
            .execute(client, op.operation, Some(op.table), &op.sql, &params)
            .await?;
        if op.versioned && rows == Some(0) {
            return Err(op.conflict());
        }
        Ok(rows.unwrap_or(0))
    }
}

/// Raw SQL without parameters is DDL or has its values written into the text: every
/// statement would be new and push useful ones out of the cache.
fn cacheable(operation: &str, params: &[Param<'_>]) -> bool {
    operation != "RAW" || !params.is_empty()
}

fn new_event<'a>(
    operation: &'static str,
    table: Option<&'static str>,
    sql: &'a str,
    param_count: usize,
) -> QueryEvent<'a> {
    QueryEvent {
        sql,
        operation,
        table,
        param_count,
        duration: None,
        rows_affected: None,
    }
}

pub(crate) fn param_refs(params: &[OwnedParam]) -> Vec<Param<'_>> {
    params.iter().map(|p| p.as_ref() as Param<'_>).collect()
}
