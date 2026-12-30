//! The async pool: accounting, cancellation, recovery and shutdown.
mod common;
use common::{eventually_async, TestDb};
use rustorm::prelude::*;
use std::time::{Duration, Instant};
use tokio::time::timeout;

const SHORT: Duration = Duration::from_millis(200);

async fn pool(test: &TestDb, max: usize) -> AsyncConnectionPool {
    AsyncConnectionPool::builder()
        .max_connections(max)
        .acquire_timeout(SHORT)
        .build(test.config.clone())
        .await
        .unwrap()
}

async fn pid(pool: &AsyncConnectionPool) -> i32 {
    let mut db = pool.acquire().await.unwrap();
    let client = &mut db.client().raw();
    client
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn invalid_settings_and_failed_connects() {
    let b = AsyncConnectionPool::builder;
    for builder in [
        b().max_connections(0),
        b().min_connections(3).max_connections(2),
        b().max_connections(usize::MAX),
        b().acquire_timeout(Duration::ZERO),
    ] {
        let result = builder
            .build(DbConfig::new("localhost", 1, "d", "u", "p"))
            .await;
        assert_eq!(
            result.map(|_| ()).unwrap_err().kind(),
            ErrorKind::Configuration
        );
    }

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let pool = b()
        .max_connections(1)
        .connect_timeout(Duration::from_millis(500))
        .build(DbConfig::new("127.0.0.1", port, "d", "u", "p"))
        .await
        .unwrap();
    for _ in 0..3 {
        let e = pool.acquire().await.map(|_| ()).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Connection);
    }
    let s = pool.stats();
    assert_eq!(
        (s.total, s.connecting, s.waiting, s.connect_failures),
        (0, 0, 0, 3)
    );
}

#[tokio::test]
async fn a_silent_server_hits_the_connect_timeout() {
    // Accepts TCP but never answers the startup message.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pool = AsyncConnectionPool::builder()
        .max_connections(1)
        .connect_timeout(SHORT)
        .build(DbConfig::new("127.0.0.1", port, "d", "u", "p"))
        .await
        .unwrap();
    let e = pool.acquire().await.map(|_| ()).unwrap_err();
    assert!(matches!(e, OrmError::ConnectTimeout) && e.is_timeout() && e.is_connection_error());

    // Cancelling a pending connection attempt releases its capacity too.
    assert!(timeout(SHORT / 4, pool.acquire()).await.is_err());
    let s = pool.stats();
    assert_eq!((s.total, s.connecting), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn waiting_is_bounded_and_cancellable() {
    let test = TestDb::new();
    let pool = pool(&test, 1).await;
    let held = pool.acquire().await.unwrap();
    let start = Instant::now();
    assert!(matches!(
        pool.acquire().await.map(|_| ()),
        Err(OrmError::PoolTimeout)
    ));
    assert!(start.elapsed() >= SHORT);
    // Dropping waiting futures leaves nothing behind.
    for _ in 0..50 {
        let _ = timeout(Duration::from_micros(100), pool.acquire()).await;
    }
    assert_eq!(
        (pool.stats().waiting, pool.stats().acquire_timeouts),
        (0, 1)
    );
    drop(held);
    pool.acquire()
        .await
        .unwrap()
        .raw_execute("SELECT 1", &[])
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn contention_never_exceeds_the_limit() {
    let test = TestDb::new();
    let pool = AsyncConnectionPool::builder()
        .max_connections(4)
        .build(test.config.clone())
        .await
        .unwrap();
    let tasks: Vec<_> = (0..200)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let mut db = pool.acquire().await.unwrap();
                db.raw_execute("SELECT 1", &[]).await.unwrap();
                assert!(pool.stats().total <= 4);
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    eventually_async("all returned", || pool.stats().in_use == 0).await;
    assert!(test.connections() <= 4);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn cancelled_queries_are_stopped_and_never_reused() {
    let test = TestDb::new();
    let pool = pool(&test, 1).await;
    let first = pid(&pool).await;
    let task = {
        let pool = pool.clone();
        tokio::spawn(async move {
            let mut db = pool.acquire().await.unwrap();
            db.raw_execute("SELECT pg_sleep(60)", &[]).await
        })
    };
    let sleeping = "SELECT count(*) FROM pg_stat_activity
        WHERE datname = current_database() AND state = 'active' AND query LIKE '%pg_sleep(60)%'
          AND pid <> pg_backend_pid()";
    eventually_async("the query runs", || test.scalar(sleeping) == "1").await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    eventually_async("the server stopped it", || test.scalar(sleeping) == "0").await;
    eventually_async("capacity is back", || pool.stats().in_use == 0).await;
    assert_ne!(
        pid(&pool).await,
        first,
        "a cancelled session must not be reused"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn random_cancellation_leaks_nothing() {
    let test = TestDb::new();
    test.sql("CREATE TABLE t (x int)");
    let pool = AsyncConnectionPool::builder()
        .max_connections(5)
        .build(test.config.clone())
        .await
        .unwrap();
    let tasks: Vec<_> = (0..300u64)
        .map(|i| {
            let pool = pool.clone();
            tokio::spawn(timeout(
                Duration::from_micros(i * 97 % 30_000),
                async move {
                    let mut db = pool.acquire().await.unwrap();
                    let mut tx = db.begin_transaction().await.unwrap();
                    tx.raw_execute("INSERT INTO t VALUES (1)", &[])
                        .await
                        .unwrap();
                    tx.raw_execute("INSERT INTO t VALUES (1)", &[])
                        .await
                        .unwrap();
                    tx.commit().await.unwrap();
                },
            ))
        })
        .collect();
    for task in tasks {
        // A cancelled task is fine; a panicked one is not.
        let _ = task.await.unwrap();
    }
    eventually_async("all returned", || {
        let s = pool.stats();
        (s.in_use, s.connecting, s.waiting) == (0, 0, 0)
    })
    .await;
    let rows: i64 = test.scalar("SELECT count(*) FROM t").parse().unwrap();
    assert_eq!(rows % 2, 0, "no transaction was half applied");
    let idle_in_tx = "SELECT count(*) FROM pg_stat_activity
        WHERE datname = current_database() AND state LIKE 'idle in transaction%'";
    assert_eq!(test.scalar(idle_in_tx), "0");
    // The full capacity is usable again.
    let mut all = Vec::new();
    for _ in 0..5 {
        all.push(pool.acquire().await.unwrap());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn session_state_does_not_leak() {
    let test = TestDb::new();
    let pool = pool(&test, 1).await;
    let first = pid(&pool).await;
    {
        let mut db = pool.acquire().await.unwrap();
        let sql =
            "SET search_path = evil; SELECT pg_advisory_lock(1); BEGIN; CREATE TABLE public.x (y int)";
        db.client().raw().batch_execute(sql).await.unwrap();
    }
    {
        let mut db = pool.acquire().await.unwrap();
        let sql = "SELECT current_setting('search_path') || (to_regclass('public.x') IS NULL)
            || (SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND pid = pg_backend_pid())";
        let row = db.client().raw().query_one(sql, &[]).await.unwrap();
        assert_eq!(row.get::<_, String>(0), "\"$user\", publictrue0");
    }
    assert_eq!(pid(&pool).await, first);
    {
        let mut db = pool.acquire().await.unwrap();
        assert!(db
            .client()
            .raw()
            .batch_execute("BEGIN; SELECT 1/0")
            .await
            .is_err());
    }
    assert_ne!(pid(&pool).await, first);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn maintenance_and_recovery() {
    let test = TestDb::new();
    let pool = AsyncConnectionPool::builder()
        .min_connections(2)
        .max_connections(4)
        .idle_timeout(Duration::from_millis(200))
        .build(test.config.clone())
        .await
        .unwrap();
    assert_eq!(pool.stats().idle, 2);
    let mut all = Vec::new();
    for _ in 0..4 {
        all.push(pool.acquire().await.unwrap());
    }
    drop(all);
    eventually_async("surplus is reaped to min", || pool.stats().total == 2).await;
    test.sql(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
         WHERE datname = current_database() AND pid <> pg_backend_pid()",
    );
    for _ in 0..4 {
        let mut db = pool.acquire().await.unwrap();
        db.raw_execute("SELECT 1", &[]).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn close_is_graceful() {
    let test = TestDb::new();
    let pool = AsyncConnectionPool::builder()
        .min_connections(2)
        .max_connections(2)
        .build(test.config.clone())
        .await
        .unwrap();
    let held = pool.acquire().await.unwrap();
    let _second = pool.acquire().await.unwrap();
    let waiter = tokio::spawn({
        let pool = pool.clone();
        async move { pool.acquire().await.map(|_| ()) }
    });
    eventually_async("someone waits", || pool.stats().waiting == 1).await;
    assert!(
        !pool.close(SHORT).await,
        "borrowed connections are still open"
    );
    assert!(matches!(waiter.await.unwrap(), Err(OrmError::PoolClosed)));
    drop((held, _second));
    assert!(pool.close(Duration::from_secs(10)).await);
    assert!(matches!(
        pool.acquire().await.map(|_| ()),
        Err(OrmError::PoolClosed)
    ));
    eventually_async("server side closed", || test.connections() == 0).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn contexts_may_be_dropped_outside_the_runtime() {
    let test = TestDb::new();
    let pool = pool(&test, 1).await;
    let db = pool.acquire().await.unwrap();
    std::thread::spawn(move || drop(db)).join().unwrap();
    pool.acquire()
        .await
        .unwrap()
        .raw_execute("SELECT 1", &[])
        .await
        .unwrap();
}

#[derive(Debug, Clone, Entity)]
#[table("things")]
struct Thing {
    id: i32,
    name: String,
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn cached_statements_live_and_die_with_their_connection() {
    let test = TestDb::new();
    test.sql("CREATE TABLE things (id int PRIMARY KEY, name text NOT NULL)");
    let pool = pool(&test, 1).await;
    for _ in 0..3 {
        let mut db = pool.acquire().await.unwrap();
        db.set::<Thing>().count().await.unwrap();
    }
    let stats = pool.stats().statement_cache;
    assert_eq!((stats.misses, stats.hits, stats.size), (1, 2, 1));

    // A cancelled query costs the connection, and its statements with it.
    let mut db = pool.acquire().await.unwrap();
    let slow = db.raw_execute("SELECT pg_sleep(30) WHERE $1", &[&true]);
    assert!(timeout(SHORT, slow).await.is_err());
    drop(db);
    eventually_async("the statements are gone", || {
        pool.stats().statement_cache.size == 0
    })
    .await;
    let mut db = pool.acquire().await.unwrap();
    db.set::<Thing>().count().await.unwrap();
    let stats = pool.stats().statement_cache;
    assert_eq!((stats.misses, stats.hits, stats.size), (3, 2, 1));
    assert_eq!(stats.invalidations, 0);
}

/// Many tasks share the pool while the schema changes under them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn cached_statements_under_concurrency() {
    let test = TestDb::new();
    test.sql("CREATE TABLE things (id int PRIMARY KEY, name text NOT NULL)");
    let pool = AsyncConnectionPool::builder()
        .max_connections(4)
        .build(test.config.clone().statement_cache(2))
        .await
        .unwrap();
    let tasks: Vec<_> = (0..32)
        .map(|task| {
            let pool = pool.clone();
            tokio::spawn(async move {
                for i in 0..20 {
                    let id = task * 100 + i;
                    let thing = Thing {
                        id,
                        name: format!("n{id}"),
                    };
                    let mut db = pool.acquire().await?;
                    db.set::<Thing>().add(&thing).await?;
                    let found = db.set::<Thing>().find(id).await?;
                    assert_eq!(found.unwrap().name, thing.name);
                    db.set::<Thing>().query().where_eq("id", id).count().await?;
                }
                OrmResult::Ok(())
            })
        })
        .collect();
    for size in [40, 50, 60] {
        test.sql(&format!(
            "ALTER TABLE things ALTER name TYPE varchar({size})"
        ));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(test.scalar("SELECT count(*) FROM things"), "640");
    let stats = pool.stats().statement_cache;
    assert_eq!(stats.hits + stats.misses, 3 * 640);
    assert!(stats.size <= 8 && stats.evictions > 0, "{stats:?}");
}

/// Finding R-6 of the review: after a network loss every dead idle connection was waited
/// for separately, five seconds each.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn a_dead_network_costs_one_check_and_not_one_per_connection() {
    let test = TestDb::new();
    let proxy = common::Proxy::start(&test.config, None);
    let config = proxy.config(&test.config);
    let pool = AsyncConnectionPool::builder()
        .max_connections(4)
        .min_connections(4)
        .build(config)
        .await
        .unwrap();
    proxy.freeze();
    let started = Instant::now();
    let mut db = pool.acquire().await.unwrap();
    db.raw_execute("SELECT 1", &[]).await.unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(9), "{took:?}");
}
