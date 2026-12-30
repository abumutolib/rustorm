use super::{
    reap, Idle, Lease, PoolBuilder, PoolOptions, PoolStats, Recycle, CHECK_TIMEOUT, RESET_SQL,
};
use crate::config::{DbConfig, Target};
use crate::context::AsyncDbContext;
use crate::driver::AsyncClient;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::trace_event;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;
use tokio_util::task::TaskTracker;

/// A connection pool for the async provider, built on Tokio and `tokio-postgres`.
///
/// ```no_run
/// # use rustorm::prelude::*;
/// # use std::time::Duration;
/// # async fn run() -> OrmResult<()> {
/// let pool = AsyncConnectionPool::builder()
///     .max_connections(32)
///     .min_connections(4)
///     .acquire_timeout(Duration::from_secs(3))
///     .connect_timeout(Duration::from_secs(5))
///     .build(DbConfig::new("localhost", 5432, "app", "app", "secret"))
///     .await?;
/// let mut db = pool.acquire().await?;
/// db.raw_execute("SELECT 1", &[]).await?;
/// # Ok(()) }
/// ```
///
/// Waiting callers are served first come, first served. Cloning is cheap and
/// shares the pool. Dropping an `acquire` future at any point gives its capacity
/// back. If a task is cancelled in the middle of a query, the server is asked to
/// cancel that query and the connection is discarded instead of reused.
#[derive(Clone)]
pub struct AsyncConnectionPool {
    inner: Arc<PoolInner>,
}

struct PoolInner {
    target: Target,
    options: PoolOptions,
    /// One permit per connection in use. Idle connections hold none; whoever
    /// gets a permit takes an idle connection first, so
    /// `idle + permits in use <= max` always holds.
    permits: Arc<Semaphore>,
    // A std mutex: held only for queue operations, never across an await.
    idle: Mutex<VecDeque<Idle<AsyncClient>>>,
    /// Connection drivers and resets; `close` waits for all of them.
    tasks: TaskTracker,
    runtime: Handle,
    connecting: AtomicUsize,
    waiting: AtomicUsize,
    connect_failures: AtomicU64,
    acquire_timeouts: AtomicU64,
}

/// Increments a gauge for as long as it lives, whether or not the future completes.
struct Gauge<'a>(&'a AtomicUsize);
impl<'a> Gauge<'a> {
    fn enter(gauge: &'a AtomicUsize) -> Self {
        gauge.fetch_add(1, Relaxed);
        Gauge(gauge)
    }
}
impl Drop for Gauge<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

struct Slot {
    pool: Arc<PoolInner>,
    permit: OwnedSemaphorePermit,
}

impl PoolInner {
    /// The guarded sections only move queue entries, so a poisoned lock still
    /// protects a consistent queue.
    fn idle(&self) -> MutexGuard<'_, VecDeque<Idle<AsyncClient>>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A caller between getting its permit and taking an idle connection counts
    /// twice, so the sum is capped at the real limit.
    fn total(&self, idle: usize) -> usize {
        let max = self.options.max;
        (idle + max.saturating_sub(self.permits.available_permits())).min(max)
    }

    /// Return a connection to the queue unless the pool was closed meanwhile.
    fn store(&self, client: AsyncClient, created: Instant) {
        let mut idle = self.idle();
        // `close` closes the semaphore before it empties the queue under this lock.
        if !self.permits.is_closed() {
            idle.push_back(Idle {
                client,
                created,
                since: Instant::now(),
            });
        }
    }

    async fn connect(&self) -> OrmResult<AsyncClient> {
        let _connecting = Gauge::enter(&self.connecting);
        let result = self.target.connect_async(&self.tasks).await;
        if let Err(_error) = &result {
            self.connect_failures.fetch_add(1, Relaxed);
            trace_event!(warn, target: "rustorm::pool", error = %_error, "connection attempt failed");
        }
        result
    }

    async fn acquire(self: &Arc<Self>) -> OrmResult<Lease<AsyncClient>> {
        #[cfg(feature = "tracing")]
        let started = Instant::now();
        let permit = {
            let _waiting = Gauge::enter(&self.waiting);
            timeout(
                self.options.acquire_timeout,
                Arc::clone(&self.permits).acquire_owned(),
            )
            .await
            .map_err(|_| {
                self.acquire_timeouts.fetch_add(1, Relaxed);
                OrmError::PoolTimeout
            })?
            .map_err(|_| OrmError::PoolClosed)?
        };
        loop {
            let candidate = self.idle().pop_back();
            let (client, created) = match candidate {
                Some(idle)
                    if !idle.client.inner.is_closed() && self.options.is_fresh(idle.created) =>
                {
                    let check = idle.client.inner.simple_query("");
                    match timeout(CHECK_TIMEOUT, check).await {
                        Ok(Ok(_)) => (idle.client, idle.created),
                        Ok(Err(_)) => continue,
                        Err(_) => {
                            // The network is gone: do not wait for each of the others too.
                            let rest = std::mem::take(&mut *self.idle());
                            drop(rest);
                            continue;
                        }
                    }
                }
                Some(_) => continue,
                None => (self.connect().await?, Instant::now()),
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
                home: Some(Box::new(Slot {
                    pool: Arc::clone(self),
                    permit,
                })),
            });
        }
    }

    /// Open connections until `min` exist, without exceeding `max`.
    async fn fill(self: &Arc<Self>) -> OrmResult<()> {
        loop {
            // Counted only after the permit is ours, so a connection that returns
            // at this moment cannot push the number above the limit.
            let Ok(_permit) = self.permits.try_acquire() else {
                return Ok(());
            };
            let used = self.options.max - self.permits.available_permits();
            if self.idle().len() + used > self.options.min {
                return Ok(());
            }
            let client = self.connect().await?;
            self.store(client, Instant::now());
        }
    }

    /// Expire idle connections and top up to `min` until the pool is closed or dropped.
    async fn maintain(pool: Weak<Self>, period: Duration) {
        loop {
            tokio::time::sleep(period).await;
            let Some(pool) = pool.upgrade() else { return };
            if pool.permits.is_closed() {
                return;
            }
            let dead = {
                let mut idle = pool.idle();
                let total = pool.total(idle.len());
                reap(&mut idle, total, &pool.options)
            };
            drop(dead);
            // A failure is counted and traced by `connect`; the next round retries.
            let _ = pool.fill().await;
        }
    }
}

impl Recycle<AsyncClient> for Slot {
    fn recycle(self: Box<Self>, client: Option<AsyncClient>, created: Instant) {
        let Some(client) = client else { return };
        let Slot { pool, permit } = *self;
        if client.inner.is_closed() {
            return;
        }
        // Each task owns a permit, so at most `max` of them exist. The runtime
        // handle is stored because a guard may be dropped outside the runtime.
        let task_pool = Arc::clone(&pool);
        pool.tasks.spawn_on(
            async move {
                let pool = task_pool;
                let reset = !client.in_flight
                    && matches!(
                        timeout(CHECK_TIMEOUT, client.inner.batch_execute(RESET_SQL)).await,
                        Ok(Ok(()))
                    );
                if reset && pool.options.is_fresh(created) {
                    pool.store(client, created);
                } else if !client.inner.is_closed() {
                    // Still busy: a cancelled query. Stop it on the server, and
                    // never reuse the session, because the cancel request could
                    // arrive late and hit the next borrower.
                    let _ = timeout(CHECK_TIMEOUT, client.cancel()).await;
                }
                drop(permit);
            },
            &pool.runtime,
        );
    }
}

impl PoolBuilder<AsyncConnectionPool> {
    /// Validate the settings and open `min_connections` connections. Must be
    /// called within a Tokio runtime, which then drives the pool's connections.
    pub async fn build(self, config: DbConfig) -> OrmResult<AsyncConnectionPool> {
        let target = self.options.resolve(config)?;
        if self.options.max > Semaphore::MAX_PERMITS {
            return Err(OrmError::Config("max_connections is too large".into()));
        }
        let inner = Arc::new(PoolInner {
            target,
            permits: Arc::new(Semaphore::new(self.options.max)),
            idle: Mutex::default(),
            tasks: TaskTracker::new(),
            runtime: Handle::current(),
            connecting: AtomicUsize::new(0),
            waiting: AtomicUsize::new(0),
            connect_failures: AtomicU64::new(0),
            acquire_timeouts: AtomicU64::new(0),
            options: self.options,
        });
        inner.fill().await?;
        let period = (inner.options.idle_timeout.min(inner.options.max_lifetime) / 2)
            .clamp(Duration::from_millis(100), Duration::from_secs(30));
        tokio::spawn(PoolInner::maintain(Arc::downgrade(&inner), period));
        Ok(AsyncConnectionPool { inner })
    }
}

impl AsyncConnectionPool {
    /// Start configuring a pool.
    pub fn builder() -> PoolBuilder<AsyncConnectionPool> {
        PoolBuilder::new()
    }

    /// Borrow a connection as an [`AsyncDbContext`]; it returns to the pool when dropped.
    ///
    /// Waits up to the acquire timeout for free capacity, then fails with
    /// [`OrmError::PoolTimeout`]. Opening a new connection is bounded
    /// separately by the connect timeout.
    pub async fn acquire(&self) -> OrmResult<AsyncDbContext> {
        let interceptors = self.inner.options.interceptors.clone();
        Ok(AsyncDbContext::from_lease(
            self.inner.acquire().await?,
            interceptors,
        ))
    }

    /// Shut down: waiting and future callers get `PoolClosed`, idle connections
    /// close, and borrowed ones close when returned.
    ///
    /// Returns `true` once every connection has terminated, or `false` if some
    /// were still open after `grace`; those keep closing in the background.
    pub async fn close(&self, grace: Duration) -> bool {
        self.inner.permits.close();
        let idle = std::mem::take(&mut *self.inner.idle());
        drop(idle);
        self.inner.tasks.close();
        timeout(grace, self.inner.tasks.wait()).await.is_ok()
    }

    /// Current counters. They are read one by one, so under load the snapshot is approximate.
    pub fn stats(&self) -> PoolStats {
        let pool = &self.inner;
        let idle = pool.idle().len();
        let total = pool.total(idle);
        let connecting = pool.connecting.load(Relaxed);
        PoolStats {
            max: pool.options.max,
            total,
            idle,
            in_use: total.saturating_sub(idle + connecting),
            connecting,
            waiting: pool.waiting.load(Relaxed),
            connect_failures: pool.connect_failures.load(Relaxed),
            acquire_timeouts: pool.acquire_timeouts.load(Relaxed),
            statement_cache: pool.target.counters.snapshot(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finding R-5 of the review: `fill` counted the connections before it had a permit, so
    /// one that came back in between was missed and the pool grew beyond its limit.
    ///
    /// The window is a few nanoseconds wide, so this checks the order instead of racing:
    /// without a free permit there is nothing to count, and the queue must not be touched.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs RUSTORM_TEST_SERVER"]
    async fn filling_reserves_capacity_before_counting() {
        let url = std::env::var("RUSTORM_TEST_SERVER").expect("RUSTORM_TEST_SERVER");
        let config = DbConfig::from_connection_string(&url).unwrap();
        assert!(config.database.starts_with("rustorm_test"));
        let builder = AsyncConnectionPool::builder();
        let builder = builder.min_connections(1).max_connections(1);
        let pool = builder.build(config).await.unwrap();
        let borrowed = pool.acquire().await.unwrap();

        let queue = pool.inner.idle();
        let (sender, receiver) = std::sync::mpsc::channel();
        let inner = Arc::clone(&pool.inner);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().build();
            sender.send(runtime.unwrap().block_on(inner.fill()).is_ok())
        });
        let filled = receiver.recv_timeout(Duration::from_secs(5));
        drop(queue);
        assert_eq!(
            filled,
            Ok(true),
            "fill looked at the queue without a permit"
        );
        drop(borrowed);
    }
}
