//! The prepared statement cache of one physical connection.
//!
//! It is owned by the connection's client, so it needs no lock, cannot be shared between
//! connections and disappears with the connection. The key is the SQL text. PostgreSQL derives
//! the parameter types from that text, so equal text means equal types; values are bound
//! separately and never become part of a key.

use crate::driver::{Driver, Param};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use tokio_postgres::{Error, Row, Statement};

/// Statements kept per connection unless configured otherwise.
pub(crate) const DEFAULT_CAPACITY: usize = 128;

/// Counters of the prepared statement cache; for a pool, summed over its connections.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatementCacheStats {
    /// Executions that reused a prepared statement.
    pub hits: u64,
    /// Executions that had to prepare one first.
    pub misses: u64,
    /// Statements closed to stay within the capacity.
    pub evictions: u64,
    /// Statements dropped because the server or the driver rejected them as outdated.
    pub invalidations: u64,
    /// Statements the server refused to prepare.
    pub prepare_failures: u64,
    /// Statements held now.
    pub size: usize,
}

#[derive(Default)]
pub(crate) struct Counters {
    hits: AtomicU64,
    misses: AtomicU64,
    evictions: AtomicU64,
    invalidations: AtomicU64,
    prepare_failures: AtomicU64,
    size: AtomicUsize,
}

impl Counters {
    pub fn snapshot(&self) -> StatementCacheStats {
        StatementCacheStats {
            hits: self.hits.load(Relaxed),
            misses: self.misses.load(Relaxed),
            evictions: self.evictions.load(Relaxed),
            invalidations: self.invalidations.load(Relaxed),
            prepare_failures: self.prepare_failures.load(Relaxed),
            size: self.size.load(Relaxed),
        }
    }
}

struct Entry {
    statement: Statement,
    used: u64,
}

pub(crate) struct StatementCache {
    capacity: usize,
    entries: HashMap<Box<str>, Entry>,
    clock: u64,
    counters: Arc<Counters>,
}

impl StatementCache {
    pub fn new(capacity: usize, counters: Arc<Counters>) -> Self {
        StatementCache {
            capacity,
            entries: HashMap::new(),
            clock: 0,
            counters,
        }
    }

    pub fn stats(&self) -> StatementCacheStats {
        self.counters.snapshot()
    }

    fn get(&mut self, sql: &str) -> Option<Statement> {
        self.clock += 1;
        let entry = self.entries.get_mut(sql)?;
        entry.used = self.clock;
        self.counters.hits.fetch_add(1, Relaxed);
        Some(entry.statement.clone())
    }

    fn insert(&mut self, sql: &str, statement: Statement) {
        if self.entries.len() >= self.capacity {
            // shortcut: a linear scan, on misses of a full cache only; use a linked list if
            // capacities of many thousands become common.
            let oldest = self.entries.iter().min_by_key(|(_, e)| e.used);
            if let Some(oldest) = oldest.map(|(sql, _)| sql.clone()) {
                self.remove(&oldest);
                self.counters.evictions.fetch_add(1, Relaxed);
            }
        }
        let used = self.clock;
        self.entries.insert(sql.into(), Entry { statement, used });
        self.counters.size.fetch_add(1, Relaxed);
    }

    /// Dropping the statement tells the server to close it.
    fn remove(&mut self, sql: &str) {
        if self.entries.remove(sql).is_some() {
            self.counters.size.fetch_sub(1, Relaxed);
        }
    }

    fn invalidate(&mut self, sql: &str) {
        self.remove(sql);
        self.counters.invalidations.fetch_add(1, Relaxed);
    }
}

impl Drop for StatementCache {
    fn drop(&mut self) {
        self.counters.size.fetch_sub(self.entries.len(), Relaxed);
    }
}

/// The server no longer accepts a prepared statement: it was deallocated, or a schema
/// change altered its result.
///
/// Both are found before execution starts. The same error with a context comes from inside
/// a function that was already running, which is a different matter.
pub(crate) fn is_stale(error: &Error) -> bool {
    error.as_db_error().is_some_and(|e| {
        e.where_().is_none()
            && (e.code().code() == "26000"
                || (e.code().code() == "0A000" && e.routine() == Some("RevalidateCachedQuery")))
    })
}

async fn prepare<C: Driver>(client: &mut C, sql: &str) -> Result<Statement, Error> {
    let result = client.prepare(sql).await;
    let cache = client.statements();
    match &result {
        Ok(statement) => cache.insert(sql, statement.clone()),
        Err(_) => {
            cache.counters.prepare_failures.fetch_add(1, Relaxed);
        }
    }
    result
}

/// Rows, or the number of affected rows.
pub(crate) enum Reply {
    Rows(Vec<Row>),
    Count(u64),
}

async fn execute<C: Driver>(
    client: &mut C,
    statement: &Statement,
    params: &[Param<'_>],
    rows: bool,
) -> Result<Reply, Error> {
    Ok(if rows {
        Reply::Rows(client.query_prepared(statement, params).await?)
    } else {
        Reply::Count(client.execute_prepared(statement, params).await?)
    })
}

/// Run `sql` as a prepared statement that is kept for the next time.
pub(crate) async fn run<C: Driver>(
    client: &mut C,
    sql: &str,
    params: &[Param<'_>],
    rows: bool,
) -> Result<Reply, Error> {
    if client.statements().capacity == 0 {
        return Ok(if rows {
            Reply::Rows(client.query(sql, params).await?)
        } else {
            Reply::Count(client.execute(sql, params).await?)
        });
    }
    let mut statement = client.statements().get(sql);
    if statement.is_none() {
        client.statements().counters.misses.fetch_add(1, Relaxed);
        statement = Some(prepare(client, sql).await?);
    }
    // The schema can change again right after preparing, hence more than one attempt.
    let mut attempts = 3;
    while let Some(current) = statement.take() {
        let error = match execute(client, &current, params, rows).await {
            Ok(reply) => return Ok(reply),
            Err(error) => error,
        };
        let stale = is_stale(&error);
        if stale || error.as_db_error().is_none() {
            // Without a server error the parameters did not fit; perhaps a column has
            // another type now.
            client.statements().invalidate(sql);
        }
        attempts -= 1;
        if stale && attempts > 0 {
            // Nothing was executed, so running it once more is safe. Inside a transaction the
            // error has aborted that; preparing then fails and the caller gets the first error.
            statement = prepare(client, sql).await.ok();
        }
        if statement.is_none() {
            return Err(error);
        }
    }
    unreachable!("the loop ends by returning")
}
