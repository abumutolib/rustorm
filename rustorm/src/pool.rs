use crate::config::DbConfig;
use crate::error::{OrmError, OrmResult};
use postgres::{Client, NoTls};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

/// A thread-safe connection pool for PostgreSQL connections.
///
/// Similar to ADO.NET connection pooling used by EF Core.
///
/// ```ignore
/// let pool = ConnectionPool::new(config, 5)?;
/// let mut conn = pool.get()?;
/// conn.client().query("SELECT 1", &[])?;
/// // connection returns to pool when `conn` is dropped
/// ```
pub struct ConnectionPool {
    inner: Arc<PoolInner>,
}

struct PoolInner {
    config: DbConfig,
    pool: Mutex<VecDeque<Client>>,
    available: Condvar,
    max_size: usize,
    current_size: Mutex<usize>,
}

impl ConnectionPool {
    /// Create a new pool. Pre-creates one connection to validate the config.
    pub fn new(config: DbConfig, max_size: usize) -> OrmResult<Self> {
        if max_size == 0 {
            return Err(OrmError::Config("Pool size must be at least 1".into()));
        }

        let pg_str = config.to_postgres_string();
        let client = Client::connect(&pg_str, NoTls)?;

        let mut pool = VecDeque::with_capacity(max_size);
        pool.push_back(client);

        Ok(ConnectionPool {
            inner: Arc::new(PoolInner {
                config,
                pool: Mutex::new(pool),
                available: Condvar::new(),
                max_size,
                current_size: Mutex::new(1),
            }),
        })
    }

    /// Borrow a connection from the pool.
    ///
    /// If no idle connections are available and the pool hasn't reached max size,
    /// a new connection is created. Otherwise, blocks until one is returned.
    ///
    /// The connection is automatically returned when the `PooledConnection` is dropped.
    pub fn get(&self) -> OrmResult<PooledConnection> {
        let mut pool = self.inner.pool.lock().unwrap();

        // Try to get an existing idle connection
        if let Some(client) = pool.pop_front() {
            return Ok(PooledConnection {
                client: Some(client),
                pool: Arc::clone(&self.inner),
            });
        }

        // Try to grow the pool
        {
            let mut current = self.inner.current_size.lock().unwrap();
            if *current < self.inner.max_size {
                *current += 1;
                drop(current);
                drop(pool);

                let pg_str = self.inner.config.to_postgres_string();
                let client = Client::connect(&pg_str, NoTls)?;
                return Ok(PooledConnection {
                    client: Some(client),
                    pool: Arc::clone(&self.inner),
                });
            }
        }

        // Wait for a connection to be returned
        loop {
            pool = self.inner.available.wait(pool).unwrap();
            if let Some(client) = pool.pop_front() {
                return Ok(PooledConnection {
                    client: Some(client),
                    pool: Arc::clone(&self.inner),
                });
            }
        }
    }

    /// Take a `Client` from the pool (will NOT be returned on drop).
    /// Use this when you need to pass ownership to `DbContext::from_client()`.
    pub fn take(&self) -> OrmResult<Client> {
        let conn = self.get()?;
        Ok(conn.take_client())
    }

    /// Number of idle connections currently in the pool.
    pub fn idle_count(&self) -> usize {
        self.inner.pool.lock().unwrap().len()
    }

    /// Total connections created (idle + in-use).
    pub fn total_count(&self) -> usize {
        *self.inner.current_size.lock().unwrap()
    }

    /// Maximum pool size.
    pub fn max_size(&self) -> usize {
        self.inner.max_size
    }
}

impl Clone for ConnectionPool {
    fn clone(&self) -> Self {
        ConnectionPool {
            inner: Arc::clone(&self.inner),
        }
    }
}

/// A connection borrowed from the pool. Returns automatically on drop.
pub struct PooledConnection {
    client: Option<Client>,
    pool: Arc<PoolInner>,
}

impl PooledConnection {
    /// Access the underlying `postgres::Client`.
    pub fn client(&mut self) -> &mut Client {
        self.client.as_mut().expect("connection already taken")
    }

    /// Take ownership of the client. It will NOT be returned to the pool.
    pub fn take_client(mut self) -> Client {
        self.client.take().expect("connection already taken")
    }
}

impl Drop for PooledConnection {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            let mut pool = self.pool.pool.lock().unwrap();
            pool.push_back(client);
            self.pool.available.notify_one();
        }
    }
}
