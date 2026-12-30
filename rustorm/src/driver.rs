//! The boundary between ORM logic and the PostgreSQL drivers.
//!
//! All ORM logic is written once, as `async` code generic over [`Driver`].
//! The blocking provider's futures never suspend, so the synchronous API
//! completes them with a single poll and needs no async runtime of its own.

use crate::statements::{StatementCache, StatementCacheStats};
use std::future::Future;
use std::time::Duration;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Error, Row, Statement};

/// A borrowed SQL parameter.
pub type Param<'a> = &'a (dyn ToSql + Sync);
/// An owned SQL parameter.
pub type OwnedParam = Box<dyn ToSql + Sync + Send>;

mod sealed {
    pub trait Sealed {}
    #[cfg(feature = "sync")]
    impl Sealed for super::BlockingClient {}
    #[cfg(feature = "async")]
    impl Sealed for super::AsyncClient {}
}

/// Minimal set of operations the ORM needs from a connection. Sealed.
pub trait Driver: sealed::Sealed + Send + Sized {
    fn query(
        &mut self,
        sql: &str,
        params: &[Param<'_>],
    ) -> impl Future<Output = Result<Vec<Row>, Error>> + Send;
    fn execute(
        &mut self,
        sql: &str,
        params: &[Param<'_>],
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    fn batch(&mut self, sql: &str) -> impl Future<Output = Result<(), Error>> + Send;
    fn prepare(&mut self, sql: &str) -> impl Future<Output = Result<Statement, Error>> + Send;
    fn query_prepared(
        &mut self,
        statement: &Statement,
        params: &[Param<'_>],
    ) -> impl Future<Output = Result<Vec<Row>, Error>> + Send;
    fn execute_prepared(
        &mut self,
        statement: &Statement,
        params: &[Param<'_>],
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    #[allow(private_interfaces)]
    fn statements(&mut self) -> &mut StatementCache;
    /// Send a rollback from `Drop`, where nothing can be awaited.
    fn rollback_on_drop(&mut self, sql: &str);
    fn sleep(duration: Duration) -> impl Future<Output = ()> + Send;
}

/// The connection type used when a generic parameter is omitted.
#[cfg(feature = "sync")]
pub type DefaultClient = BlockingClient;
/// The connection type used when a generic parameter is omitted.
#[cfg(all(feature = "async", not(feature = "sync")))]
pub type DefaultClient = AsyncClient;

/// A `postgres::Client` with its prepared statements. Dereferences to the client.
#[cfg(feature = "sync")]
pub struct BlockingClient {
    pub(crate) inner: postgres::Client,
    pub(crate) statements: StatementCache,
}

#[cfg(feature = "sync")]
impl BlockingClient {
    /// Counters of the prepared statement cache; for a pooled connection, of the whole pool.
    pub fn statement_cache_stats(&self) -> StatementCacheStats {
        self.statements.stats()
    }
}

#[cfg(feature = "sync")]
impl std::ops::Deref for BlockingClient {
    type Target = postgres::Client;
    fn deref(&self) -> &postgres::Client {
        &self.inner
    }
}

#[cfg(feature = "sync")]
impl std::ops::DerefMut for BlockingClient {
    fn deref_mut(&mut self) -> &mut postgres::Client {
        &mut self.inner
    }
}

#[cfg(feature = "sync")]
impl Driver for BlockingClient {
    async fn query(&mut self, sql: &str, params: &[Param<'_>]) -> Result<Vec<Row>, Error> {
        self.inner.query(sql, params)
    }
    async fn execute(&mut self, sql: &str, params: &[Param<'_>]) -> Result<u64, Error> {
        self.inner.execute(sql, params)
    }
    async fn batch(&mut self, sql: &str) -> Result<(), Error> {
        self.inner.batch_execute(sql)
    }
    async fn prepare(&mut self, sql: &str) -> Result<Statement, Error> {
        self.inner.prepare(sql)
    }
    async fn query_prepared(
        &mut self,
        statement: &Statement,
        params: &[Param<'_>],
    ) -> Result<Vec<Row>, Error> {
        self.inner.query(statement, params)
    }
    async fn execute_prepared(
        &mut self,
        statement: &Statement,
        params: &[Param<'_>],
    ) -> Result<u64, Error> {
        self.inner.execute(statement, params)
    }
    #[allow(private_interfaces)]
    fn statements(&mut self) -> &mut StatementCache {
        &mut self.statements
    }
    fn rollback_on_drop(&mut self, sql: &str) {
        // A failure here means the connection is gone, which also rolls back.
        let _ = self.batch_execute(sql);
    }
    async fn sleep(duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Complete a future produced by the blocking provider.
#[cfg(feature = "sync")]
pub(crate) fn block_ready<F: Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        // Invariant: `impl Driver for BlockingClient` contains no suspension point.
        std::task::Poll::Pending => unreachable!("blocking driver future suspended"),
    }
}

/// A `tokio-postgres` client plus what is needed to abandon it safely.
#[cfg(feature = "async")]
pub struct AsyncClient {
    pub(crate) inner: tokio_postgres::Client,
    pub(crate) connector: crate::config::Connector,
    pub(crate) statements: StatementCache,
    /// Set while an ORM operation is awaiting the server. Still set after the
    /// operation's future was dropped, i.e. the task was cancelled mid-query.
    pub(crate) in_flight: bool,
}

#[cfg(feature = "async")]
impl AsyncClient {
    /// The underlying `tokio-postgres` client.
    pub fn raw(&mut self) -> &mut tokio_postgres::Client {
        &mut self.inner
    }

    /// Counters of the prepared statement cache; for a pooled connection, of the whole pool.
    pub fn statement_cache_stats(&self) -> StatementCacheStats {
        self.statements.stats()
    }

    /// Ask the server to abort whatever this connection is running.
    pub(crate) fn cancel(&self) -> impl Future<Output = ()> + Send + 'static {
        let token = self.inner.cancel_token();
        let connector = self.connector.clone();
        async move {
            // Best effort: the connection is discarded either way.
            let _ = match connector {
                crate::config::Connector::Plain => token.cancel_query(tokio_postgres::NoTls).await,
                #[cfg(feature = "tls-rustls")]
                crate::config::Connector::Rustls(tls) => token.cancel_query(tls).await,
            };
        }
    }
}

#[cfg(feature = "async")]
impl Driver for AsyncClient {
    async fn query(&mut self, sql: &str, params: &[Param<'_>]) -> Result<Vec<Row>, Error> {
        self.in_flight = true;
        let result = self.inner.query(sql, params).await;
        self.in_flight = false;
        result
    }
    async fn execute(&mut self, sql: &str, params: &[Param<'_>]) -> Result<u64, Error> {
        self.in_flight = true;
        let result = self.inner.execute(sql, params).await;
        self.in_flight = false;
        result
    }
    async fn batch(&mut self, sql: &str) -> Result<(), Error> {
        self.in_flight = true;
        let result = self.inner.batch_execute(sql).await;
        self.in_flight = false;
        result
    }
    async fn prepare(&mut self, sql: &str) -> Result<Statement, Error> {
        self.in_flight = true;
        let result = self.inner.prepare(sql).await;
        self.in_flight = false;
        result
    }
    async fn query_prepared(
        &mut self,
        statement: &Statement,
        params: &[Param<'_>],
    ) -> Result<Vec<Row>, Error> {
        self.in_flight = true;
        let result = self.inner.query(statement, params).await;
        self.in_flight = false;
        result
    }
    async fn execute_prepared(
        &mut self,
        statement: &Statement,
        params: &[Param<'_>],
    ) -> Result<u64, Error> {
        self.in_flight = true;
        let result = self.inner.execute(statement, params).await;
        self.in_flight = false;
        result
    }
    #[allow(private_interfaces)]
    fn statements(&mut self) -> &mut StatementCache {
        &mut self.statements
    }
    fn rollback_on_drop(&mut self, sql: &str) {
        // The driver queues the message on first poll; the protocol is ordered,
        // so the rollback runs before anything sent later on this connection.
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = std::pin::pin!(self.inner.batch_execute(sql)).poll(&mut cx);
    }
    async fn sleep(duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}

/// Expand an API block once per enabled provider.
///
/// `$api!(client type, [async]?, wait macro)` keeps both public surfaces identical.
macro_rules! for_each_provider {
    ($api:ident) => {
        #[cfg(feature = "sync")]
        $api!(crate::driver::BlockingClient, [], blocking);
        #[cfg(feature = "async")]
        $api!(crate::driver::AsyncClient, [async], awaited);
    };
}
#[cfg(feature = "sync")]
macro_rules! blocking {
    ($e:expr) => {
        crate::driver::block_ready($e)
    };
}
#[cfg(feature = "async")]
macro_rules! awaited {
    ($e:expr) => {
        $e.await
    };
}
#[cfg(feature = "async")]
pub(crate) use awaited;
#[cfg(feature = "sync")]
pub(crate) use blocking;
pub(crate) use for_each_provider;
