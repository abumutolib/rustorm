use super::{
    reap, Idle, Lease, PoolBuilder, PoolOptions, PoolStats, Recycle, CHECK_TIMEOUT, RESET_SQL,
};
use crate::config::{DbConfig, Target};
use crate::context::DbContext;
use crate::driver::BlockingClient;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::trace_event;
use postgres::Client;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// A thread-safe connection pool for the blocking provider.
///
/// ```no_run
/// # use rustorm::prelude::*;
/// # use std::time::Duration;
/// # fn run() -> OrmResult<()> {
/// let pool = ConnectionPool::builder()
///     .max_connections(16)
///     .acquire_timeout(Duration::from_secs(3))
///     .build(DbConfig::new("localhost", 5432, "app", "app", "secret"))?;
/// let mut db = pool.context()?;
/// db.raw_execute("SELECT 1", &[])?;
/// # Ok(()) } // the connection returns to the pool here
/// ```
///
/// Waiting callers are served first come, first served. Cloning is cheap and
/// shares the pool. Idle connections expire when the pool is next used; there is
/// no background thread, so `min_connections` is established by `build` only.
#[derive(Clone)]
pub struct ConnectionPool {
    inner: Arc<PoolInner>,
}

struct PoolInner {
    target: Target,
    options: PoolOptions,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    idle: VecDeque<Idle<BlockingClient>>,
    /// Reservations held by borrowers, including `connecting`.
    reserved: usize,
    connecting: usize,
    /// Tickets of waiting callers, oldest first.
    queue: VecDeque<u64>,
    next_ticket: u64,
    connect_failures: u64,
    acquire_timeouts: u64,
    closed: bool,
}

/// One unit of capacity; released on drop.
struct Slot(Option<Arc<PoolInner>>);

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(pool) = self.0.take() {
            pool.recover().reserved -= 1;
            pool.changed.notify_all();
        }
    }
}

impl PoolInner {
    /// Lock for bookkeeping that must happen even after a panic elsewhere. The
    /// guarded sections only move counters and cannot leave them half-updated.
    fn recover(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for capacity and take an idle connection in the same step, so the
    /// counters are consistent whenever the lock is free.
    fn reserve(self: &Arc<Self>) -> OrmResult<(Slot, Option<Idle<BlockingClient>>)> {
        // A poisoned pool hands out nothing more.
        let mut state = self.state.lock().map_err(|_| OrmError::PoolClosed)?;
        let deadline = Instant::now() + self.options.acquire_timeout;
        let ticket = state.next_ticket;
        state.next_ticket += 1;
        state.queue.push_back(ticket);
        let result = loop {
            if state.closed {
                break Err(OrmError::PoolClosed);
            }
            if state.queue.front() == Some(&ticket) && state.reserved < self.options.max {
                state.reserved += 1;
                // Most recently used first, so surplus connections can go idle.
                break Ok(state.idle.pop_back());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                state.acquire_timeouts += 1;
                break Err(OrmError::PoolTimeout);
            }
            state = match self.changed.wait_timeout(state, left) {
                Ok((guard, _)) => guard,
                Err(poisoned) => {
                    state = poisoned.into_inner().0;
                    break Err(OrmError::PoolClosed);
                }
            };
        };
        state.queue.retain(|t| *t != ticket);
        drop(state);
        // The next in line may be able to proceed as well.
        self.changed.notify_all();
        result.map(|idle| (Slot(Some(Arc::clone(self))), idle))
    }

    fn connect(&self) -> OrmResult<BlockingClient> {
        self.recover().connecting += 1;
        let result = self.target.connect_sync();
        let mut state = self.recover();
        state.connecting -= 1;
        if result.is_err() {
            state.connect_failures += 1;
        }
        drop(state);
        if let Err(_error) = &result {
            trace_event!(warn, target: "rustorm::pool", error = %_error, "connection attempt failed");
        }
        result
    }

    fn acquire(self: &Arc<Self>) -> OrmResult<Lease<BlockingClient>> {
        #[cfg(feature = "tracing")]
        let started = Instant::now();
        let dead = {
            let mut state = self.recover();
            let total = state.idle.len() + state.reserved;
            reap(&mut state.idle, total, &self.options)
        };
        drop(dead);
        let (slot, mut candidate) = self.reserve()?;
        loop {
            let (client, created) = match candidate {
                Some(mut idle) => {
                    let started = Instant::now();
                    if !self.options.is_fresh(idle.created)
                        || idle.client.is_valid(CHECK_TIMEOUT).is_err()
                    {
                        if started.elapsed() >= CHECK_TIMEOUT {
                            // The network is gone: do not wait for each of the others too.
                            // Dropping a client waits for the server's reply, so that happens
                            // elsewhere, until the operating system gives the connections up.
                            let mut dead = std::mem::take(&mut self.recover().idle);
                            dead.push_back(idle);
                            let _ = std::thread::Builder::new()
                                .name("rustorm-close".into())
                                .spawn(move || drop(dead));
                        }
                        candidate = self.recover().idle.pop_back();
                        continue;
                    }
                    (idle.client, idle.created)
                }
                None => (self.connect()?, Instant::now()),
            };
            trace_event!(
                debug,
                target: "rustorm::pool",
                wait_ms = started.elapsed().as_secs_f64() * 1000.0,
                "connection acquired"
            );
            return Ok(Lease {
                client: Some(client),
                created,
                home: Some(Box::new(slot)),
            });
        }
    }
}

impl Recycle<BlockingClient> for Slot {
    fn recycle(mut self: Box<Self>, client: Option<BlockingClient>, created: Instant) {
        let Some(mut client) = client else { return };
        let Some(pool) = self.0.clone() else { return };
        let reusable = !client.is_closed()
            && pool.options.is_fresh(created)
            && !pool.recover().closed
            && client.batch_execute(RESET_SQL).is_ok();
        if !reusable {
            return;
        }
        let mut state = pool.recover();
        // Checked again under the lock: `close` may have run during the reset.
        if !state.closed {
            state.idle.push_back(Idle {
                client,
                created,
                since: Instant::now(),
            });
            // Released together with the push, not by the drop of `self`.
            state.reserved -= 1;
            self.0 = None;
            drop(state);
            pool.changed.notify_all();
        }
    }
}

impl PoolBuilder<ConnectionPool> {
    /// Validate the settings and open `min_connections` connections.
    pub fn build(self, config: DbConfig) -> OrmResult<ConnectionPool> {
        let target = self.options.resolve(config)?;
        let pool = ConnectionPool {
            inner: Arc::new(PoolInner {
                target,
                state: Mutex::default(),
                changed: Condvar::new(),
                options: self.options,
            }),
        };
        for _ in 0..pool.inner.options.min {
            let client = pool.inner.connect()?;
            let now = Instant::now();
            pool.inner.recover().idle.push_back(Idle {
                client,
                created: now,
                since: now,
            });
        }
        Ok(pool)
    }
}

impl ConnectionPool {
    /// Start configuring a pool.
    pub fn builder() -> PoolBuilder<ConnectionPool> {
        PoolBuilder::new()
    }

    /// Create a pool with default timeouts. Opens one connection to validate the config.
    pub fn new(config: DbConfig, max_size: usize) -> OrmResult<Self> {
        Self::builder()
            .max_connections(max_size)
            .min_connections(1.min(max_size))
            .build(config)
    }

    /// Borrow a connection; it returns to the pool when dropped.
    ///
    /// Waits up to the acquire timeout for free capacity, then fails with
    /// [`OrmError::PoolTimeout`].
    pub fn get(&self) -> OrmResult<PooledConnection> {
        Ok(PooledConnection {
            lease: self.inner.acquire()?,
        })
    }

    /// Borrow a connection as a [`DbContext`]; it returns to the pool when dropped.
    pub fn context(&self) -> OrmResult<DbContext> {
        let interceptors = self.inner.options.interceptors.clone();
        Ok(DbContext::from_lease(self.inner.acquire()?, interceptors))
    }

    /// Take a `Client` out of the pool permanently.
    ///
    /// Its capacity is released at once, so the server may see more than
    /// `max_connections` sessions while extracted clients are alive.
    #[deprecated(
        since = "0.3.0",
        note = "this defeats pooling; use `pool.context()` for a DbContext that returns its connection"
    )]
    pub fn take(&self) -> OrmResult<Client> {
        Ok(self.get()?.take_client())
    }

    /// Stop handing out connections: waiting and future callers get
    /// `PoolClosed`, idle connections close now, borrowed ones when returned.
    pub fn close(&self) {
        let idle = {
            let mut state = self.inner.recover();
            state.closed = true;
            std::mem::take(&mut state.idle)
        };
        self.inner.changed.notify_all();
        drop(idle);
    }

    /// Current counters.
    pub fn stats(&self) -> PoolStats {
        let state = self.inner.recover();
        PoolStats {
            max: self.inner.options.max,
            total: state.idle.len() + state.reserved,
            idle: state.idle.len(),
            in_use: state.reserved.saturating_sub(state.connecting),
            connecting: state.connecting,
            waiting: state.queue.len(),
            connect_failures: state.connect_failures,
            acquire_timeouts: state.acquire_timeouts,
            statement_cache: self.inner.target.counters.snapshot(),
        }
    }

    /// Number of idle connections currently in the pool.
    pub fn idle_count(&self) -> usize {
        self.stats().idle
    }

    /// Total connections (idle, in use and being established).
    pub fn total_count(&self) -> usize {
        self.stats().total
    }

    /// Maximum pool size.
    pub fn max_size(&self) -> usize {
        self.inner.options.max
    }
}

/// A connection borrowed from the pool. Returns automatically on drop.
pub struct PooledConnection {
    lease: Lease<BlockingClient>,
}

impl PooledConnection {
    /// Access the underlying `postgres::Client`.
    pub fn client(&mut self) -> &mut Client {
        self.lease.client()
    }

    /// Take ownership of the client. It will not return to the pool, and its
    /// capacity is released exactly once, now.
    pub fn take_client(self) -> Client {
        self.lease.take().inner
    }
}
