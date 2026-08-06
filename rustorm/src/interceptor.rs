use std::sync::Arc;
use std::time::{Duration, Instant};

/// Event describing a query execution.
pub struct QueryEvent<'a> {
    /// The SQL being executed
    pub sql: &'a str,
    /// Number of parameters
    pub param_count: usize,
    /// Execution duration (set in after_query)
    pub duration: Option<Duration>,
    /// Rows affected (set in after_query)
    pub rows_affected: Option<u64>,
}

/// Trait for intercepting database queries.
///
/// Implement this to add logging, auditing, metrics, or caching.
/// Similar to EF Core's `DbCommandInterceptor`.
///
/// ```ignore
/// struct MyInterceptor;
/// impl QueryInterceptor for MyInterceptor {
///     fn before_query(&self, event: &QueryEvent) -> bool {
///         println!("Executing: {}", event.sql);
///         true // return false to suppress execution
///     }
/// }
/// ctx.add_interceptor(Arc::new(MyInterceptor));
/// ```
pub trait QueryInterceptor: Send + Sync {
    /// Called before a query executes. Return `false` to suppress execution.
    fn before_query(&self, _event: &QueryEvent) -> bool {
        true
    }

    /// Called after a query executes successfully.
    fn after_query(&self, _event: &QueryEvent) {}

    /// Called when a query fails.
    fn on_error(&self, _sql: &str, _error: &str) {}
}

/// A query logger that prints all SQL to stderr.
///
/// ```ignore
/// ctx.add_interceptor(Arc::new(PrintLogger));
/// ```
pub struct PrintLogger;

impl QueryInterceptor for PrintLogger {
    fn before_query(&self, event: &QueryEvent) -> bool {
        eprintln!(
            "[SQL] Executing: {} (params: {})",
            event.sql, event.param_count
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
        eprintln!("[SQL ERROR] {}\n  Query: {}", error, sql);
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
                    event.sql
                );
            }
        }
    }
}

// ─── Internal helpers used by DbSet and QueryBuilder ──────────

/// Execute a query through the interceptor chain.
pub(crate) fn intercepted_query(
    interceptors: &[Arc<dyn QueryInterceptor>],
    client: &mut postgres::Client,
    sql: &str,
    params: &[&(dyn postgres::types::ToSql + Sync)],
) -> crate::error::OrmResult<Vec<postgres::Row>> {
    let start = Instant::now();

    for i in interceptors {
        let event = QueryEvent {
            sql,
            param_count: params.len(),
            duration: None,
            rows_affected: None,
        };
        if !i.before_query(&event) {
            return Ok(Vec::new());
        }
    }

    match client.query(sql, params) {
        Ok(rows) => {
            let duration = start.elapsed();
            for i in interceptors {
                let event = QueryEvent {
                    sql,
                    param_count: params.len(),
                    duration: Some(duration),
                    rows_affected: Some(rows.len() as u64),
                };
                i.after_query(&event);
            }
            Ok(rows)
        }
        Err(e) => {
            for i in interceptors {
                i.on_error(sql, &e.to_string());
            }
            Err(e.into())
        }
    }
}

/// Execute a statement through the interceptor chain.
pub(crate) fn intercepted_execute(
    interceptors: &[Arc<dyn QueryInterceptor>],
    client: &mut postgres::Client,
    sql: &str,
    params: &[&(dyn postgres::types::ToSql + Sync)],
) -> crate::error::OrmResult<u64> {
    let start = Instant::now();

    for i in interceptors {
        let event = QueryEvent {
            sql,
            param_count: params.len(),
            duration: None,
            rows_affected: None,
        };
        if !i.before_query(&event) {
            return Ok(0);
        }
    }

    match client.execute(sql, params) {
        Ok(rows) => {
            let duration = start.elapsed();
            for i in interceptors {
                let event = QueryEvent {
                    sql,
                    param_count: params.len(),
                    duration: Some(duration),
                    rows_affected: Some(rows),
                };
                i.after_query(&event);
            }
            Ok(rows)
        }
        Err(e) => {
            for i in interceptors {
                i.on_error(sql, &e.to_string());
            }
            Err(e.into())
        }
    }
}
