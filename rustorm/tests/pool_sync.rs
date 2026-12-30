//! The blocking pool: accounting, waiting, recovery and session isolation.
mod common;
use common::{eventually, run_sql, TestDb};
use rustorm::prelude::*;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const SHORT: Duration = Duration::from_millis(200);

fn pool(test: &TestDb, max: usize) -> ConnectionPool {
    ConnectionPool::builder()
        .max_connections(max)
        .acquire_timeout(SHORT)
        .build(test.config.clone())
        .unwrap()
}

#[test]
fn invalid_settings_are_rejected() {
    let config = || DbConfig::new("localhost", 1, "rustorm_test", "u", "p");
    let build = |b: rustorm::pool::PoolBuilder<ConnectionPool>| b.build(config()).map(|_| ());
    let b = ConnectionPool::builder;
    for result in [
        build(b().max_connections(0)),
        build(b().min_connections(3).max_connections(2)),
        build(b().acquire_timeout(Duration::ZERO)),
        build(b().idle_timeout(Duration::ZERO)),
        build(b().max_lifetime(Duration::ZERO)),
        build(b().connect_timeout(Duration::ZERO)),
        build(b().acquire_timeout(Duration::MAX)),
        ConnectionPool::new(config(), 0).map(|_| ()),
    ] {
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Configuration);
    }
}

#[test]
fn failed_connects_release_capacity() {
    // A port that was free a moment ago refuses connections.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let pool = ConnectionPool::builder()
        .max_connections(1)
        .connect_timeout(Duration::from_millis(500))
        .build(DbConfig::new("127.0.0.1", port, "d", "u", "p"))
        .unwrap();
    for _ in 0..3 {
        assert_eq!(
            pool.get().map(|_| ()).unwrap_err().kind(),
            ErrorKind::Connection
        );
    }
    let stats = pool.stats();
    assert_eq!(
        (
            stats.total,
            stats.connecting,
            stats.waiting,
            stats.connect_failures
        ),
        (0, 0, 0, 3)
    );
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn waiting_is_bounded_and_wakes_up() {
    let test = TestDb::new();
    let pool = pool(&test, 1);
    let held = pool.get().unwrap();
    let start = Instant::now();
    assert!(matches!(pool.get().map(|_| ()), Err(OrmError::PoolTimeout)));
    assert!(start.elapsed() >= SHORT && start.elapsed() < Duration::from_secs(5));
    assert_eq!(
        (pool.stats().acquire_timeouts, pool.stats().waiting),
        (1, 0)
    );
    drop(held);

    // The default timeout: this waiter must succeed even on a busy machine.
    let pool = ConnectionPool::builder()
        .max_connections(1)
        .build(test.config.clone())
        .unwrap();
    let held = pool.get().unwrap();
    let (tx, rx) = mpsc::channel();
    let waiter = pool.clone();
    let thread = thread::spawn(move || tx.send(waiter.get().is_ok()).unwrap());
    eventually("someone waits", || pool.stats().waiting == 1);
    drop(held);
    assert!(rx.recv_timeout(Duration::from_secs(30)).unwrap());
    thread.join().unwrap();
    eventually("all returned", || pool.stats().in_use == 0);
    assert_eq!((pool.total_count(), pool.idle_count()), (1, 1));
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
#[allow(deprecated)]
fn extraction_releases_capacity_once() {
    let test = TestDb::new();
    let pool = pool(&test, 1);
    let taken: Vec<_> = (0..3).map(|_| pool.take().unwrap()).collect();
    assert_eq!((pool.total_count(), pool.idle_count()), (0, 0));
    drop(taken);
    assert_eq!(pool.total_count(), 0);
    let _held = pool.get().unwrap();
    assert_eq!(pool.total_count(), 1);
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn contention_never_exceeds_the_limit() {
    let test = TestDb::new();
    let pool = ConnectionPool::builder()
        .max_connections(4)
        .build(test.config.clone())
        .unwrap();
    thread::scope(|s| {
        for _ in 0..24 {
            s.spawn(|| {
                for _ in 0..20 {
                    let mut db = pool.context().unwrap();
                    db.raw_execute("SELECT 1", &[]).unwrap();
                    assert!(pool.stats().total <= 4);
                }
            });
        }
    });
    let stats = pool.stats();
    assert_eq!(
        (stats.in_use, stats.waiting, stats.acquire_timeouts),
        (0, 0, 0)
    );
    assert!(stats.idle >= 1 && stats.idle <= 4);
    assert!(test.connections() <= 4);
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn session_state_does_not_leak() {
    let test = TestDb::new();
    test.sql("CREATE TABLE t (x int); INSERT INTO t VALUES (1)");
    let role = format!("rustorm_test_role_{}", std::process::id());
    run_sql(&test.config, &format!("CREATE ROLE {role}")).unwrap();
    let pool = pool(&test, 1);
    let pid = |pool: &ConnectionPool| -> i32 {
        let mut c = pool.get().unwrap();
        c.client()
            .query_one("SELECT pg_backend_pid()", &[])
            .unwrap()
            .get(0)
    };
    let first = pid(&pool);
    {
        let mut c = pool.get().unwrap();
        c.client()
            .batch_execute(&format!(
                "SET search_path = evil; SET statement_timeout = 12345; LISTEN x;
                 CREATE TEMP TABLE tmp (x int); SELECT pg_advisory_lock(1);
                 SET ROLE {role}; BEGIN; "
            ))
            .unwrap();
        c.client()
            .batch_execute("RESET ROLE; UPDATE public.t SET x = 2")
            .unwrap();
        c.client()
            .batch_execute(&format!("SET ROLE {role}"))
            .unwrap();
    }
    assert_eq!(pid(&pool), first, "a clean reset keeps the connection");
    let mut c = pool.get().unwrap();
    let row = c
        .client()
        .query_one(
            "SELECT current_setting('search_path'), current_setting('statement_timeout'),
                    current_user::text = session_user::text, to_regclass('pg_temp.tmp') IS NULL,
                    (SELECT count(*) FROM pg_locks WHERE locktype = 'advisory'
                        AND pid = pg_backend_pid()),
                    (SELECT count(*) FROM pg_listening_channels()), (SELECT x FROM public.t)",
            &[],
        )
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "\"$user\", public");
    assert_eq!(row.get::<_, String>(1), "0");
    assert!(row.get::<_, bool>(2) && row.get::<_, bool>(3));
    assert_eq!((row.get::<_, i64>(4), row.get::<_, i64>(5)), (0, 0));
    assert_eq!(
        row.get::<_, i32>(6),
        1,
        "the open transaction was rolled back"
    );
    drop(c);

    // A connection returned inside a failed transaction is replaced.
    {
        let mut c = pool.get().unwrap();
        c.client().batch_execute("BEGIN").unwrap();
        assert!(c.client().batch_execute("SELECT 1/0").is_err());
    }
    assert_ne!(pid(&pool), first);
    run_sql(&test.config, &format!("DROP ROLE {role}")).unwrap();
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn dead_and_expired_connections_are_replaced() {
    let test = TestDb::new();
    let pool = pool(&test, 2);
    drop(pool.get().unwrap());
    test.sql(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
         WHERE datname = current_database() AND pid <> pg_backend_pid()",
    );
    let mut db = pool.context().unwrap();
    db.raw_execute("SELECT 1", &[]).unwrap();
    drop(db);
    assert_eq!(pool.total_count(), 1);

    let pool = ConnectionPool::builder()
        .min_connections(1)
        .max_connections(3)
        .idle_timeout(Duration::from_millis(50))
        .build(test.config.clone())
        .unwrap();
    let all: Vec<_> = (0..3).map(|_| pool.get().unwrap()).collect();
    drop(all);
    assert_eq!(pool.idle_count(), 3);
    thread::sleep(Duration::from_millis(80));
    drop(pool.get().unwrap());
    assert_eq!(
        pool.idle_count(),
        1,
        "surplus idle connections close, min stays"
    );
    let pid = |pool: &ConnectionPool| -> i32 {
        let mut c = pool.get().unwrap();
        c.client()
            .query_one("SELECT pg_backend_pid()", &[])
            .unwrap()
            .get(0)
    };
    let pool = ConnectionPool::builder()
        .min_connections(1)
        .max_lifetime(Duration::from_millis(500))
        .build(test.config.clone())
        .unwrap();
    let old = pid(&pool);
    thread::sleep(Duration::from_millis(550));
    assert_ne!(pid(&pool), old, "max_lifetime applies below min as well");
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn close_wakes_waiters_and_drops_connections() {
    let test = TestDb::new();
    let pool = ConnectionPool::builder()
        .max_connections(1)
        .build(test.config.clone())
        .unwrap();
    let held = pool.get().unwrap();
    let waiter = {
        let pool = pool.clone();
        thread::spawn(move || pool.get().map(|_| ()))
    };
    eventually("someone waits", || pool.stats().waiting == 1);
    pool.close();
    assert!(matches!(waiter.join().unwrap(), Err(OrmError::PoolClosed)));
    assert!(matches!(pool.get().map(|_| ()), Err(OrmError::PoolClosed)));
    drop(held);
    assert_eq!(pool.total_count(), 0);
    eventually("server side closed", || test.connections() == 0);
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn a_panicking_borrower_returns_its_connection() {
    let test = TestDb::new();
    let pool = pool(&test, 1);
    let inner = pool.clone();
    let result = thread::spawn(move || {
        let mut db = inner.context().unwrap();
        let _tx = db.begin_transaction().unwrap();
        panic!("expected by this test");
    })
    .join();
    assert!(result.is_err());
    pool.context()
        .unwrap()
        .raw_execute("SELECT 1", &[])
        .unwrap();
    assert_eq!(pool.total_count(), 1);
}

#[derive(Debug, Entity)]
#[table("things")]
struct Thing {
    id: i32,
    name: String,
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn cached_statements_live_and_die_with_their_connection() {
    let test = TestDb::new();
    test.sql("CREATE TABLE things (id int PRIMARY KEY, name text NOT NULL)");
    let pool = pool(&test, 1);
    let count = || {
        let mut db = pool.context().unwrap();
        db.set::<Thing>().count()
    };
    for _ in 0..3 {
        count().unwrap(); // each time another borrower of the same connection
    }
    let stats = pool.stats().statement_cache;
    assert_eq!((stats.misses, stats.hits, stats.size), (1, 2, 1));

    // Its replacement has never heard of the old statement.
    test.sql("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE pid <> pg_backend_pid() AND datname = current_database()");
    eventually("the backend is gone", || test.connections() == 0);
    count().unwrap();
    let stats = pool.stats().statement_cache;
    assert_eq!((stats.misses, stats.hits, stats.size), (2, 2, 1));
    assert_eq!(stats.invalidations, 0);
    pool.close();
    assert_eq!(pool.stats().statement_cache.size, 0);
}

/// Finding R-6 of the review: after a network loss every dead idle connection was waited
/// for separately, five seconds each.
#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn a_dead_network_costs_one_check_and_not_one_per_connection() {
    let test = TestDb::new();
    let proxy = common::Proxy::start(&test.config, None);
    let config = proxy.config(&test.config);
    let pool = ConnectionPool::builder()
        .max_connections(4)
        .min_connections(4)
        .build(config)
        .unwrap();
    proxy.freeze();
    let started = Instant::now();
    let mut db = pool.context().unwrap();
    db.raw_execute("SELECT 1", &[]).unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(9), "{took:?}");
    assert_eq!(pool.stats().total, 1);
}

#[test]
fn a_silent_server_hits_the_connect_timeout() {
    // Accepts TCP but never answers the startup message.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let config = DbConfig::new(
        "127.0.0.1",
        listener.local_addr().unwrap().port(),
        "d",
        "u",
        "p",
    );
    let pool = ConnectionPool::builder()
        .max_connections(1)
        .connect_timeout(SHORT)
        .build(config)
        .unwrap();
    let started = Instant::now();
    for _ in 0..2 {
        let e = pool.context().map(|_| ()).unwrap_err();
        assert!(matches!(e, OrmError::ConnectTimeout), "{e}");
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    let stats = pool.stats();
    assert_eq!((stats.total, stats.connecting), (0, 0));

    // Attempts that hang do not pile up without limit.
    let impatient = DbConfig::new(
        "127.0.0.1",
        listener.local_addr().unwrap().port(),
        "d",
        "u",
        "p",
    );
    let pool = ConnectionPool::builder()
        .max_connections(1)
        .connect_timeout(Duration::from_millis(5))
        .build(impatient)
        .unwrap();
    for _ in 0..32 {
        pool.context().map(|_| ()).unwrap_err();
    }
    let started = Instant::now();
    for _ in 0..1000 {
        pool.context().map(|_| ()).unwrap_err();
    }
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(4),
        "still starting attempts: {took:?}"
    );
}
