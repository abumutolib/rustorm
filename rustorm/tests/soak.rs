//! Reliability under load, faults and time. Not part of plain `cargo test`:
//!
//! ```sh
//! RUSTORM_SOAK=short cargo test -p rustorm --release --all-features --test soak -- --nocapture
//! ```
//!
//! `short` takes about a minute, `extended` ten, `long` four hours; `RUSTORM_SOAK_SECONDS`
//! overrides the length. It needs `RUSTORM_TEST_PG_BIN` and starts a private server, which it
//! crashes, restarts and disconnects while the load runs. See docs/reports/R19-RELIABILITY.md.
mod common;

use common::{eventually_async, Cluster};
use rustorm::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Counts live heap bytes, which shows a leak on every platform.
struct Counting;
static LIVE: AtomicI64 = AtomicI64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as i64, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as i64, Relaxed);
        System.dealloc(pointer, layout)
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

const ACCOUNTS: i32 = 200;

#[derive(Debug, Clone, Entity)]
#[table("accounts")]
struct Account {
    id: i32,
    balance: i64,
    #[row_version]
    version: i32,
}

/// Exactly one current record per slot; every replacement leaves a receipt.
#[derive(Debug, Clone, Entity)]
#[table("records")]
struct Record {
    #[primary_key]
    id: Uuid,
    slot: i32,
    replaced_by: Option<Uuid>,
}

#[derive(Debug, Clone, Entity)]
#[table("receipts")]
struct Receipt {
    #[primary_key]
    operation: Uuid,
    record: Uuid,
}

#[derive(Default)]
struct Tally {
    done: AtomicU64,
    failed: Mutex<BTreeMap<String, u64>>,
    unexpected: Mutex<Vec<String>>,
    latencies: Mutex<Vec<u32>>,
    /// Operations whose commit was acknowledged, and those whose outcome was unknown.
    acknowledged: Mutex<Vec<Uuid>>,
    unknown: Mutex<Vec<Uuid>>,
    max_total: AtomicUsize,
    max_waiting: AtomicUsize,
}

impl Tally {
    fn fail(&self, error: &OrmError) {
        let kind = format!("{:?}", error.kind());
        *self.failed.lock().unwrap().entry(kind).or_default() += 1;
        // Faults are injected, so these have to occur. Anything else is a defect.
        let expected = error.is_transient()
            || error.is_retryable_transaction()
            || matches!(
                error.kind(),
                ErrorKind::PoolClosed
                    | ErrorKind::ConcurrencyConflict
                    | ErrorKind::UnknownCommitOutcome
            );
        if !expected {
            self.unexpected.lock().unwrap().push(error.to_string());
        }
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

async fn transfer(db: &mut AsyncDbContext, from: i32, to: i32) -> OrmResult<()> {
    let mut tx = db.begin_transaction().await?;
    // Ordered, so that two transfers cannot deadlock.
    let mut pair = tx
        .set::<Account>()
        .query()
        .where_in("id", vec![from, to])
        .order_by("id")
        .for_update()
        .to_list()
        .await?;
    let [first, second] = pair.as_mut_slice() else {
        return Ok(()); // the same account twice
    };
    first.balance -= 5;
    second.balance += 5;
    tx.set::<Account>().update(first).await?;
    tx.set::<Account>().update(second).await?;
    tx.commit().await
}

async fn replace(db: &mut AsyncDbContext, slot: i32, operation: Uuid) -> OrmResult<bool> {
    let mut tx = db.begin_transaction().await?;
    let current = tx
        .set::<Record>()
        .query()
        .where_eq("slot", slot)
        .where_null("replaced_by")
        .for_update()
        .first()
        .await?;
    // A competitor replaced the row while this waited for its lock.
    let Some(mut old) = current else {
        return Ok(false);
    };
    let new = Record {
        id: Uuid::new_v4(),
        slot,
        replaced_by: None,
    };
    old.replaced_by = Some(new.id);
    tx.set::<Record>().update(&old).await?;
    tx.set::<Record>().add(&new).await?;
    let receipt = Receipt {
        operation,
        record: new.id,
    };
    tx.set::<Receipt>().add(&receipt).await?;
    tx.commit().await?;
    Ok(true)
}

async fn step(pool: &AsyncConnectionPool, random: &mut Random, tally: &Tally) -> OrmResult<()> {
    let id = random.below(ACCOUNTS as u64) as i32 + 1;
    let mut db = pool.acquire().await?;
    match random.below(100) {
        0..=49 => {
            let started = Instant::now();
            let found = db.set::<Account>().find(id).await?;
            let took = started.elapsed().as_micros() as u32;
            if random.below(8) == 0 {
                tally.latencies.lock().unwrap().push(took);
            }
            assert_eq!(found.expect("accounts are never deleted").id, id);
        }
        50..=64 => {
            let other = random.below(ACCOUNTS as u64) as i32 + 1;
            transfer(&mut db, id, other).await?;
        }
        65..=74 => {
            let operation = Uuid::new_v4();
            match replace(&mut db, id % 10, operation).await {
                Ok(true) => tally.acknowledged.lock().unwrap().push(operation),
                Ok(false) => {}
                Err(e) if e.kind() == ErrorKind::UnknownCommitOutcome => {
                    tally.unknown.lock().unwrap().push(operation);
                    return Err(e);
                }
                Err(e) => return Err(e),
            }
        }
        75..=82 => {
            // A conditional update that loses against a newer version changes nothing.
            let account = db.set::<Account>().find(id).await?.unwrap();
            db.set::<Account>().update(&account).await?;
        }
        83..=90 => {
            // More shapes of SQL than the cache holds.
            let conditions = vec!["balance > $1"; random.below(40) as usize + 1].join(" AND ");
            let sql = format!("SELECT * FROM accounts WHERE id = 1 AND {conditions}");
            db.raw_query::<Account>(&sql, &[&-1_000_000_000i64]).await?;
        }
        91..=94 => {
            // The caller goes away in the middle of a query.
            let slow = db.raw_execute("SELECT pg_sleep($1)", &[&5.0f64]);
            let _ = tokio::time::timeout(Duration::from_millis(random.below(15)), slow).await;
        }
        95..=97 => {
            // An early return in the middle of a transaction.
            let mut tx = db.begin_transaction().await?;
            tx.raw_execute("UPDATE accounts SET balance = 0 WHERE id = $1", &[&id])
                .await?;
        }
        _ => {
            let mut tx = db.begin_transaction().await?;
            tx.raw_execute("SELECT pg_sleep($1)", &[&0.05f64]).await?;
            tx.commit().await?;
        }
    }
    Ok(())
}

/// Break something every now and then until `stop`.
async fn chaos(cluster: Arc<Cluster>, stop: Arc<AtomicBool>, length: Duration, restarts: u32) {
    let config = cluster.config.clone();
    let sql = |sql: String| {
        let config = config.clone();
        // Fails while the server is down, which is fine.
        tokio::task::spawn_blocking(move || common::run_sql(&config, &sql).is_ok())
    };
    let started = Instant::now();
    let mut restarted = 0;
    let mut round = 0;
    while !stop.load(Relaxed) {
        tokio::time::sleep(Duration::from_millis(150)).await;
        round += 1;
        let _ = match round % 4 {
            0 => sql("SELECT pg_terminate_backend(pid) FROM pg_stat_activity
                 WHERE datname = current_database() AND pid <> pg_backend_pid() ORDER BY random() LIMIT 2"
                .into()),
            1 => sql(format!(
                "SET lock_timeout = 100; ALTER TABLE accounts ALTER note TYPE varchar({})",
                50 + round
            )),
            2 => {
                let config = config.clone();
                tokio::spawn(async move {
                    // Every instance of an application may do this when it starts.
                    let ops = vec![MigrationOp::RawSql("ALTER TABLE records SET (fillfactor = 90)".into())];
                    let list = [Migration::new(1, "fill factor", ops).allow_raw_sql()];
                    let Ok(mut db) = AsyncDbContext::connect_with(&config).await else { return false };
                    let mut migrator = db.migrator().lock_timeout(Duration::from_millis(500));
                    migrator.run(&list).await.is_ok()
                })
            }
            _ => sql("SELECT 1".into()),
        }
        .await;
        if restarted < restarts && started.elapsed() > length * (restarted + 1) / (restarts + 1) {
            restarted += 1;
            let cluster = Arc::clone(&cluster);
            tokio::task::spawn_blocking(move || {
                cluster.down();
                cluster.up();
            })
            .await
            .unwrap();
        }
    }
}

struct Phase {
    pool: usize,
    tasks: usize,
    restarts: u32,
}

/// One pool from start to shutdown. Returns the median latency of a lookup in µs.
async fn phase(cluster: &Arc<Cluster>, phase: &Phase, length: Duration, last: bool) -> u32 {
    let pool = AsyncConnectionPool::builder()
        .max_connections(phase.pool)
        .min_connections(phase.pool / 4)
        .acquire_timeout(Duration::from_secs(2))
        .connect_timeout(Duration::from_secs(2))
        .idle_timeout(Duration::from_millis(700))
        .max_lifetime(Duration::from_secs(3))
        .build(cluster.config.clone().statement_cache(16))
        .await
        .unwrap();
    let tally = Arc::new(Tally::default());
    let stop = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let workers: Vec<_> = (0..phase.tasks)
        .map(|n| {
            let (pool, tally, stop) = (pool.clone(), Arc::clone(&tally), Arc::clone(&stop));
            let mut random = Random((n as u64 + 1) * 0x9E37_79B9_7F4A_7C15);
            tokio::spawn(async move {
                while !stop.load(Relaxed) {
                    match step(&pool, &mut random, &tally).await {
                        Ok(()) => {
                            tally.done.fetch_add(1, Relaxed);
                        }
                        Err(error) => {
                            tally.fail(&error);
                            if error.kind() == ErrorKind::PoolClosed {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(random.below(20))).await;
                        }
                    }
                }
            })
        })
        .collect();
    let faults = tokio::spawn(chaos(
        Arc::clone(cluster),
        Arc::clone(&stop),
        length,
        phase.restarts,
    ));
    while started.elapsed() < length {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let stats = pool.stats();
        tally.max_total.fetch_max(stats.total, Relaxed);
        tally.max_waiting.fetch_max(stats.waiting, Relaxed);
    }
    if last {
        // Shut down while everything is still running.
        assert!(
            pool.close(Duration::from_secs(20)).await,
            "shutdown took too long"
        );
    }
    stop.store(true, Relaxed);
    for worker in workers {
        worker.await.unwrap();
    }
    faults.await.unwrap();

    if !last {
        // All capacity comes back, and the pool works after every fault.
        eventually_async("the pool is idle", || {
            let stats = pool.stats();
            (stats.in_use, stats.connecting, stats.waiting) == (0, 0, 0)
        })
        .await;
        let mut held = Vec::new();
        for _ in 0..phase.pool {
            held.push(pool.acquire().await.expect("full capacity after the load"));
        }
        drop(held);
        assert!(pool.close(Duration::from_secs(20)).await);
    }
    let query = |sql: &str| common::run_sql(&cluster.config, sql).unwrap().remove(0);
    let own = "SELECT count(*) - 1 FROM pg_stat_activity WHERE datname = current_database() AND backend_type = 'client backend'";
    eventually_async("all sessions have ended", || query(own) == "0").await;

    // Nothing was lost, doubled or half applied.
    let expected = (i64::from(ACCOUNTS) * 1000).to_string();
    assert_eq!(query("SELECT sum(balance) FROM accounts"), expected);
    let current =
        "SELECT count(*) || ' ' || count(DISTINCT slot) FROM records WHERE replaced_by IS NULL";
    assert_eq!(query(current), "10 10");
    let chain = "SELECT count(*) - 10 FROM records WHERE (SELECT count(*) FROM receipts) = (SELECT count(*) - 10 FROM records)";
    assert_eq!(query(chain), query("SELECT count(*) FROM receipts"));
    let acknowledged = std::mem::take(&mut *tally.acknowledged.lock().unwrap());
    let unknown = std::mem::take(&mut *tally.unknown.lock().unwrap());
    let found = |ids: &[Uuid]| -> usize {
        let list: Vec<_> = ids.iter().map(|id| format!("'{id}'")).collect();
        let list = if list.is_empty() {
            "NULL".into()
        } else {
            list.join(",")
        };
        let sql = format!("SELECT count(*) FROM receipts WHERE operation IN ({list})");
        query(&sql).parse().unwrap()
    };
    assert_eq!(
        found(&acknowledged),
        acknowledged.len(),
        "an acknowledged commit is missing"
    );
    let unexpected = std::mem::take(&mut *tally.unexpected.lock().unwrap());
    assert!(
        unexpected.is_empty(),
        "{} unexpected errors, such as {:?}",
        unexpected.len(),
        &unexpected[..unexpected.len().min(3)]
    );
    assert!(tally.max_total.load(Relaxed) <= phase.pool);
    let done = tally.done.load(Relaxed);
    assert!(done > 0);

    let mut times = std::mem::take(&mut *tally.latencies.lock().unwrap());
    times.sort_unstable();
    let at = |q: f64| {
        times
            .get(((times.len().max(1) - 1) as f64 * q) as usize)
            .copied()
            .unwrap_or(0)
    };
    let cache = pool.stats().statement_cache;
    let failed: Vec<_> = tally
        .failed
        .lock()
        .unwrap()
        .iter()
        .map(|(kind, n)| format!("{kind} {n}"))
        .collect();
    let ratio = 100.0 * cache.hits as f64 / (cache.hits + cache.misses).max(1) as f64;
    println!(
        "| {} | {} | {:.0} | {done} | {:.0} | {} | {} | {} | {ratio:.0} % / {} / {} | {} of {} | {} | {} |",
        phase.pool,
        phase.tasks,
        started.elapsed().as_secs_f64(),
        done as f64 / length.as_secs_f64(),
        at(0.5),
        at(0.99),
        tally.max_waiting.load(Relaxed),
        cache.evictions,
        cache.invalidations,
        found(&unknown),
        unknown.len(),
        LIVE.load(Relaxed) / 1024,
        failed.join(", "),
    );
    at(0.5)
}

/// The blocking pool under the same kind of faults.
fn blocking(cluster: &Cluster, length: Duration) {
    let pool = ConnectionPool::builder()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(2))
        .max_lifetime(Duration::from_secs(1))
        .build(cluster.config.clone().statement_cache(4))
        .unwrap();
    let (done, failed) = (AtomicU64::new(0), AtomicU64::new(0));
    let started = Instant::now();
    std::thread::scope(|scope| {
        for n in 0..16u64 {
            let (pool, done, failed) = (&pool, &done, &failed);
            scope.spawn(move || {
                let mut random = Random(n + 1);
                while started.elapsed() < length {
                    let id = random.below(ACCOUNTS as u64) as i32 + 1;
                    let result = pool.context().and_then(|mut db| {
                        let mut tx = db.begin_transaction()?;
                        let account = tx
                            .set::<Account>()
                            .query()
                            .where_eq("id", id)
                            .for_update()
                            .single()?;
                        tx.set::<Account>().update(&account)?;
                        if random.below(4) == 0 {
                            return Ok(()); // rolls back
                        }
                        tx.commit()
                    });
                    match result {
                        Ok(()) => done.fetch_add(1, Relaxed),
                        Err(e) => {
                            assert!(
                                e.is_transient() || e.kind() == ErrorKind::UnknownCommitOutcome,
                                "{e}"
                            );
                            failed.fetch_add(1, Relaxed)
                        }
                    };
                }
            });
        }
        while started.elapsed() < length {
            std::thread::sleep(Duration::from_millis(200));
            let _ = common::run_sql(
                &cluster.config,
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() LIMIT 1",
            );
        }
    });
    let stats = pool.stats();
    assert_eq!((stats.in_use, stats.connecting, stats.waiting), (0, 0, 0));
    assert!(stats.total <= 4);
    pool.close();
    let (done, failed) = (done.load(Relaxed), failed.load(Relaxed));
    assert!(done > 0);
    println!("\nBlocking pool, 4 connections, 16 threads, {length:?}: {done} transactions, {failed} failed as expected.");
}

fn main() {
    let profile = std::env::var("RUSTORM_SOAK").unwrap_or_else(|_| "short".into());
    let seconds = match (std::env::var("RUSTORM_SOAK_SECONDS"), profile.as_str()) {
        (Ok(seconds), _) => seconds.parse().expect("RUSTORM_SOAK_SECONDS"),
        (_, "short") => 45,
        (_, "extended") => 600,
        (_, "long") => 4 * 3600,
        _ => panic!("RUSTORM_SOAK must be short, extended or long"),
    };
    // Nothing here may run without a limit, not even a deadlock.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(seconds * 2 + 180));
        eprintln!("the soak test hangs");
        std::process::exit(3);
    });
    let cluster = Arc::new(Cluster::start("soak", |_| "max_connections = 200".into()));
    let setup = format!(
        "CREATE TABLE accounts (id int PRIMARY KEY, balance bigint NOT NULL, version int NOT NULL, note varchar(50));
         INSERT INTO accounts SELECT n, 1000, 0 FROM generate_series(1, {ACCOUNTS}) n;
         CREATE TABLE records (id uuid PRIMARY KEY, slot int NOT NULL, replaced_by uuid);
         CREATE UNIQUE INDEX one_current ON records (slot) WHERE replaced_by IS NULL;
         INSERT INTO records SELECT gen_random_uuid(), n FROM generate_series(0, 9) n;
         CREATE TABLE receipts (operation uuid PRIMARY KEY, record uuid NOT NULL)"
    );
    common::run_sql(&cluster.config, &setup).unwrap();

    let make = |pool, tasks, restarts| Phase {
        pool,
        tasks,
        restarts,
    };
    let cycle = [
        make(8, 50, 0),
        make(1, 1, 0),
        make(1, 10, 1),
        make(2, 50, 1),
        make(16, 100, 1),
        make(32, 500, 2),
        make(8, 50, 0),
    ];
    // Long profiles repeat the cycle, so that growth over time becomes visible.
    let cycles = (seconds / 300).max(1);
    let length = Duration::from_secs(seconds) / (cycles as u32 * cycle.len() as u32 + 1);
    println!("profile {profile}: {seconds} s, {cycles} cycle(s), {length:.1?} per phase\n");
    println!("| Pool | Tasks | s | Operations | per s | P50 µs | P99 µs | Max. waiting | Cache hits / evicted / outdated | Unknown commits that had succeeded | Heap KiB | Failures by kind |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let started = Instant::now();
    let (mut medians, mut heap) = (Vec::new(), Vec::new());
    for n in 0..cycles {
        for (i, one) in cycle.iter().enumerate() {
            let last = n + 1 == cycles && i + 1 == cycle.len();
            let median = runtime.block_on(phase(&cluster, one, length, last));
            if (one.pool, one.tasks) == (8, 50) {
                medians.push(median);
                heap.push(LIVE.load(Relaxed));
            }
        }
    }
    let tasks = runtime.metrics().num_alive_tasks();
    blocking(&cluster, length);
    let growth = (heap[heap.len() - 1] - heap[0]) / 1024;
    println!(
        "Took {:.0} s. The same phase first and last: median {} µs and {} µs, heap {growth:+} KiB. Tokio tasks left: {tasks}.",
        started.elapsed().as_secs_f64(),
        medians[0],
        medians[medians.len() - 1],
    );
    assert!(growth < 4096, "the heap grew by {growth} KiB");
    assert!(tasks <= 1, "{tasks} tasks are still alive");
    println!("soak passed");
}
