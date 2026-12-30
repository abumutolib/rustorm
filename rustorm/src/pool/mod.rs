//! Bounded connection pools for the blocking and async providers.
//!
//! Both follow the same rules:
//!
//! * A borrower reserves capacity first, then reuses an idle connection or opens
//!   one. The reservation is an RAII value, so a failed connect, an early return
//!   or a cancelled task gives it back exactly once.
//! * No lock is held during network I/O.
//! * An idle connection is checked with a round trip before it is handed out.
//! * A returned connection is reset before reuse: open transactions, session
//!   settings, role, cursors, advisory locks, temporary tables and `LISTEN`s do
//!   not survive. If the reset fails the connection is discarded.

#[cfg(feature = "async")]
mod asynchronous;
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "async")]
pub use asynchronous::AsyncConnectionPool;
#[cfg(feature = "sync")]
pub use sync::{ConnectionPool, PooledConnection};

use crate::config::{DbConfig, Target};
use crate::error::{OrmError, OrmResult};
use crate::interceptor::QueryInterceptor;
use crate::statements::StatementCacheStats;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `DISCARD ALL` without `DEALLOCATE ALL`, which would break statements the
/// driver has cached.
///
/// BEGIN + ROLLBACK ends any transaction the borrower left open. If that
/// transaction had failed, BEGIN is rejected and the connection is discarded.
const RESET_SQL: &str = "BEGIN; ROLLBACK; CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; \
    RESET ROLE; RESET ALL; UNLISTEN *; SELECT pg_advisory_unlock_all(); DISCARD TEMP; \
    DISCARD SEQUENCES";

/// How long the liveness check may take before a connection is dropped. In the
/// async pool this also limits the reset; the blocking driver cannot limit it.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct PoolOptions {
    min: usize,
    max: usize,
    acquire_timeout: Duration,
    connect_timeout: Option<Duration>,
    idle_timeout: Duration,
    max_lifetime: Duration,
    interceptors: Vec<Arc<dyn QueryInterceptor>>,
}

impl PoolOptions {
    /// Validate, and resolve the driver settings once for all connections.
    fn resolve(&self, config: DbConfig) -> OrmResult<Target> {
        let zero = [self.acquire_timeout, self.idle_timeout, self.max_lifetime]
            .iter()
            .any(Duration::is_zero);
        let problem = if self.max == 0 {
            "Pool size must be at least 1"
        } else if self.min > self.max {
            "min_connections must not exceed max_connections"
        } else if zero {
            "Pool timeouts must be greater than zero"
        } else if Instant::now().checked_add(self.acquire_timeout).is_none() {
            "acquire_timeout is too large"
        } else {
            let config = match self.connect_timeout {
                Some(timeout) => config.connect_timeout(timeout),
                None => config,
            };
            return config.target();
        };
        Err(OrmError::Config(problem.into()))
    }

    fn is_fresh(&self, created: Instant) -> bool {
        created.elapsed() < self.max_lifetime
    }
}

/// Configures a [`ConnectionPool`] or an [`AsyncConnectionPool`].
///
/// Defaults: 0–10 connections, 30 s acquire timeout, 10 min idle timeout,
/// 30 min maximum lifetime, connect timeout from [`DbConfig`].
#[must_use]
pub struct PoolBuilder<P> {
    options: PoolOptions,
    _pool: PhantomData<fn() -> P>,
}

impl<P> PoolBuilder<P> {
    fn new() -> Self {
        PoolBuilder {
            options: PoolOptions {
                min: 0,
                max: 10,
                acquire_timeout: Duration::from_secs(30),
                connect_timeout: None,
                idle_timeout: Duration::from_secs(600),
                max_lifetime: Duration::from_secs(1800),
                interceptors: Vec::new(),
            },
            _pool: PhantomData,
        }
    }

    /// Connections opened by `build` and never closed for being idle.
    pub fn min_connections(mut self, n: usize) -> Self {
        self.options.min = n;
        self
    }

    /// Upper bound on open connections, including ones being established.
    pub fn max_connections(mut self, n: usize) -> Self {
        self.options.max = n;
        self
    }

    /// Overrides [`DbConfig::connect_timeout`].
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.options.connect_timeout = Some(timeout);
        self
    }

    /// How long a caller may wait for free capacity before `PoolTimeout`.
    pub fn acquire_timeout(mut self, timeout: Duration) -> Self {
        self.options.acquire_timeout = timeout;
        self
    }

    /// Close connections above `min_connections` that were unused for this long.
    pub fn idle_timeout(mut self, timeout: Duration) -> Self {
        self.options.idle_timeout = timeout;
        self
    }

    /// Do not reuse a connection older than this.
    pub fn max_lifetime(mut self, lifetime: Duration) -> Self {
        self.options.max_lifetime = lifetime;
        self
    }

    /// Install an interceptor on every context created by this pool.
    pub fn interceptor(mut self, interceptor: Arc<dyn QueryInterceptor>) -> Self {
        self.options.interceptors.push(interceptor);
        self
    }
}

/// A snapshot of a pool. `total == idle + in_use + connecting`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PoolStats {
    pub max: usize,
    pub total: usize,
    pub idle: usize,
    /// Held by callers, or being checked or reset.
    pub in_use: usize,
    pub connecting: usize,
    /// Callers waiting for capacity.
    pub waiting: usize,
    /// Failed connection attempts since the pool was created.
    pub connect_failures: u64,
    /// Acquisitions that ended in `PoolTimeout` since the pool was created.
    pub acquire_timeouts: u64,
    /// Summed over the pool's connections, including closed ones.
    pub statement_cache: StatementCacheStats,
}

struct Idle<C> {
    client: C,
    created: Instant,
    since: Instant,
}

/// Remove connections that are too old or were idle too long (keeping `min`).
/// The caller drops the result after releasing its lock: closing does I/O.
fn reap<C>(
    idle: &mut std::collections::VecDeque<Idle<C>>,
    total: usize,
    options: &PoolOptions,
) -> Vec<Idle<C>> {
    let mut spare = total.saturating_sub(options.min);
    let mut dead = Vec::new();
    let mut i = 0;
    while i < idle.len() {
        let stale = !options.is_fresh(idle[i].created);
        let unused = spare > 0 && idle[i].since.elapsed() >= options.idle_timeout;
        if stale || unused {
            spare = spare.saturating_sub(1);
            dead.extend(idle.remove(i));
        } else {
            i += 1;
        }
    }
    dead
}

/// Takes a connection back when its borrower is done with it.
pub(crate) trait Recycle<C>: Send {
    /// `None` means the client was extracted: only release the reservation.
    fn recycle(self: Box<Self>, client: Option<C>, created: Instant);
}

/// A client that returns to where it came from when dropped.
pub(crate) struct Lease<C> {
    client: Option<C>,
    created: Instant,
    home: Option<Box<dyn Recycle<C>>>,
}

impl<C> Lease<C> {
    /// A connection that belongs to no pool and is closed on drop.
    pub fn owned(client: C) -> Self {
        Lease {
            client: Some(client),
            created: Instant::now(),
            home: None,
        }
    }

    pub fn client(&mut self) -> &mut C {
        // Invariant: only `take` empties the slot, and it consumes the lease.
        self.client.as_mut().expect("lease holds a client")
    }

    #[cfg(feature = "sync")]
    fn take(mut self) -> C {
        self.client.take().expect("lease holds a client")
    }
}

impl<C> Drop for Lease<C> {
    fn drop(&mut self) {
        if let Some(home) = self.home.take() {
            home.recycle(self.client.take(), self.created);
        }
    }
}
