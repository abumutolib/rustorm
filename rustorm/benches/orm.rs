//! Latency and throughput against the plain drivers. See docs/benchmarks/0.3.0/README.md.
//!
//! ```sh
//! cargo bench -p rustorm --all-features --bench orm      # needs RUSTORM_TEST_PG_BIN
//! ```
//!
//! A small harness of its own, because P95 and P99 are required and Criterion reports neither.
//! It starts a private server with durable settings, so commits cost what they cost in reality.
#[path = "../tests/common/mod.rs"]
mod common;

use common::Cluster;
use rustorm::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_postgres::types::ToSql;
use uuid::Uuid;

/// Counts allocations: the part of the cost that a fast network would expose.
struct Counting;
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        System.dealloc(pointer, layout)
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Debug, Clone, Entity)]
#[table("items")]
struct Item {
    #[auto_increment]
    id: i32,
    name: String,
    amount: i64,
    active: bool,
}

#[derive(Debug, Clone, Entity)]
#[table("docs")]
struct Doc {
    id: i32,
    body: String,
    #[row_version]
    version: i32,
}

#[derive(Debug, Clone, Entity)]
#[table("records")]
struct Record {
    #[primary_key]
    id: Uuid,
    slot: i32,
    replaced_by: Option<Uuid>,
}

fn item(id: i32) -> Item {
    Item {
        id,
        name: format!("item {id}"),
        amount: 7,
        active: true,
    }
}

/// One measurement: sorted latencies in µs, operations per second, allocations per operation.
struct Run {
    times: Vec<f64>,
    rate: f64,
    allocations: u64,
}

#[derive(Default)]
struct Results(Vec<(&'static str, String, Vec<Run>)>);

impl Results {
    fn add(
        &mut self,
        op: &'static str,
        variant: &str,
        mut times: Vec<f64>,
        wall: Duration,
        allocations: u64,
    ) {
        times.sort_by(f64::total_cmp);
        let run = Run {
            rate: times.len() as f64 / wall.as_secs_f64(),
            allocations: allocations / times.len() as u64,
            times,
        };
        match self.0.iter_mut().find(|r| r.0 == op && r.1 == variant) {
            Some(found) => found.2.push(run),
            None => self.0.push((op, variant.into(), vec![run])),
        }
    }

    /// Percentiles over all samples. The range is that of the medians of single rounds, and
    /// the last column compares with the plain driver round by round, because this kind of
    /// machine changes its speed between rounds.
    fn print(&self) {
        println!("| Operation | Variant | Samples | P50 µs | P95 µs | P99 µs | Per s | P50 of the rounds | Allocations | P50 against the driver |");
        println!("|---|---|---|---|---|---|---|---|---|---|");
        let middle = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            (
                values[0],
                values[values.len() / 2],
                values[values.len() - 1],
            )
        };
        let medians = |runs: &[Run]| -> Vec<f64> {
            runs.iter().map(|r| r.times[r.times.len() / 2]).collect()
        };
        let mut order: Vec<&'static str> = Vec::new();
        for (op, ..) in &self.0 {
            if !order.contains(op) {
                order.push(op);
            }
        }
        for op in order {
            for (_, variant, runs) in self.0.iter().filter(|r| r.0 == op) {
                let mut all: Vec<f64> = runs.iter().flat_map(|r| r.times.clone()).collect();
                all.sort_by(f64::total_cmp);
                let at = |q: f64| all[((all.len() - 1) as f64 * q) as usize];
                let (low, _, high) = middle(medians(runs));
                let plain = if variant.contains("async") || variant.contains("tokio") {
                    "tokio-postgres"
                } else {
                    "postgres"
                };
                let base = self.0.iter().find(|r| r.0 == op && r.1 == plain);
                let ratio = base.map_or("".into(), |base| {
                    let pairs = medians(runs).into_iter().zip(medians(&base.2));
                    format!("× {:.2}", middle(pairs.map(|(a, b)| a / b).collect()).1)
                });
                println!(
                    "| {op} | {variant} | {} | {:.0} | {:.0} | {:.0} | {:.0} | {low:.0}–{high:.0} | {} | {ratio} |",
                    all.len(),
                    at(0.5),
                    at(0.95),
                    at(0.99),
                    middle(runs.iter().map(|r| r.rate).collect()).1,
                    runs[0].allocations,
                );
            }
        }
    }
}

/// Time `$n` runs of `$body` after a fifth as many for warm-up. Any error stops the program.
macro_rules! bench {
    ($results:ident, $op:expr, $variant:expr, $n:expr, $body:expr) => {{
        for _ in 0..$n / 5 {
            black_box($body);
        }
        let mut times = Vec::with_capacity($n);
        let allocations = ALLOCATIONS.load(Relaxed);
        let start = Instant::now();
        for _ in 0..$n {
            let one = Instant::now();
            black_box($body);
            times.push(one.elapsed().as_secs_f64() * 1e6);
        }
        let wall = start.elapsed();
        let allocations = ALLOCATIONS.load(Relaxed) - allocations;
        $results.add($op, $variant, times, wall, allocations);
    }};
}
macro_rules! ready {
    ($e:expr) => {
        $e
    };
}
macro_rules! wait {
    ($e:expr) => {
        $e.await
    };
}

const READ: usize = 400;
const WRITE: usize = 100;

const ONE: &str = "read one row by key";
const INDEXED: &str = "read 10 rows by index";
const MANY: &str = "read 1000 rows";
const INSERT: &str = "insert";
const UPDATE: &str = "update";
const CONDITIONAL: &str = "update with row version";
const LOCKED: &str = "transaction: lock row, update";
const REPLACE: &str = "atomic replacement (4 statements)";

const SQL: [(&str, &str); 7] = [
    (
        ONE,
        "SELECT id, name, amount, active FROM items WHERE id = $1",
    ),
    (
        INDEXED,
        "SELECT id, name, amount, active FROM items WHERE amount = $1",
    ),
    (
        MANY,
        "SELECT id, name, amount, active FROM items ORDER BY id LIMIT 1000",
    ),
    (
        INSERT,
        "INSERT INTO items (name, amount, active) VALUES ($1, $2, $3)",
    ),
    (
        UPDATE,
        "UPDATE items SET name = $1, amount = $2, active = $3 WHERE id = $4",
    ),
    (
        CONDITIONAL,
        "UPDATE docs SET body = $1, version = version + 1 WHERE id = $2 AND version = $3",
    ),
    (
        LOCKED,
        "SELECT id, name, amount, active FROM items WHERE id = $1 FOR UPDATE",
    ),
];
const CURRENT: &str =
    "SELECT id, slot, replaced_by FROM records WHERE slot = $1 AND replaced_by IS NULL FOR UPDATE";
const RETIRE: &str = "UPDATE records SET replaced_by = $1 WHERE id = $2";
const SUCCEED: &str = "INSERT INTO records (id, slot, replaced_by) VALUES ($1, $2, NULL)";

fn raw_item(row: &tokio_postgres::Row) -> Item {
    Item {
        id: row.get(0),
        name: row.get(1),
        amount: row.get(2),
        active: row.get(3),
    }
}

/// The plain driver. `$s!(sql)` yields what to execute: the text or a prepared statement.
macro_rules! driver {
    ($results:ident, $variant:expr, $db:ident, $w:ident, $s:ident, $version:ident) => {
        let sql = |op: &str| SQL.iter().find(|s| s.0 == op).unwrap().1;
        let one = $s!(sql(ONE));
        let mut next = 0;
        bench!($results, ONE, $variant, READ, {
            next = next % 1000 + 1;
            raw_item(&$w!($db.query_one(one, &[&next])).unwrap())
        });
        let indexed = $s!(sql(INDEXED));
        bench!($results, INDEXED, $variant, READ, {
            let rows = $w!($db.query(indexed, &[&100_005i64])).unwrap();
            rows.iter().map(raw_item).collect::<Vec<_>>()
        });
        let many = $s!(sql(MANY));
        bench!($results, MANY, $variant, 100, {
            let rows = $w!($db.query(many, &[])).unwrap();
            rows.iter().map(raw_item).collect::<Vec<_>>()
        });
        let insert = $s!(sql(INSERT));
        bench!($results, INSERT, $variant, WRITE, {
            $w!($db.execute(insert, &[&"item 0", &7i64, &true])).unwrap()
        });
        let update = $s!(sql(UPDATE));
        bench!($results, UPDATE, $variant, WRITE, {
            $w!($db.execute(update, &[&"item 5", &7i64, &true, &5])).unwrap()
        });
        let conditional = $s!(sql(CONDITIONAL));
        bench!($results, CONDITIONAL, $variant, WRITE, {
            let n = $w!($db.execute(conditional, &[&"text", &1, &$version])).unwrap();
            assert_eq!(n, 1);
            $version += 1;
        });
        let locked = $s!(sql(LOCKED));
        bench!($results, LOCKED, $variant, WRITE, {
            #[allow(unused_mut)] // needed by the blocking driver only
            let mut tx = $w!($db.transaction()).unwrap();
            let row = raw_item(&$w!(tx.query_one(locked, &[&5])).unwrap());
            let params: [&(dyn ToSql + Sync); 4] = [&row.name, &row.amount, &row.active, &row.id];
            $w!(tx.execute(update, &params)).unwrap();
            $w!(tx.commit()).unwrap()
        });
        let (current, retire, succeed) = ($s!(CURRENT), $s!(RETIRE), $s!(SUCCEED));
        bench!($results, REPLACE, $variant, WRITE, {
            #[allow(unused_mut)] // needed by the blocking driver only
            let mut tx = $w!($db.transaction()).unwrap();
            let old: Uuid = $w!(tx.query_one(current, &[&1])).unwrap().get(0);
            let new = Uuid::new_v4();
            $w!(tx.execute(retire, &[&new, &old])).unwrap();
            $w!(tx.execute(succeed, &[&new, &1])).unwrap();
            $w!(tx.commit()).unwrap()
        });
    };
}

/// The same operations through Rustorm.
macro_rules! orm {
    ($results:ident, $variant:expr, $db:ident, $w:ident, $version:ident) => {
        let mut next = 0;
        bench!($results, ONE, $variant, READ, {
            next = next % 1000 + 1;
            $w!($db.set::<Item>().find(next)).unwrap().unwrap()
        });
        bench!($results, INDEXED, $variant, READ, {
            $w!($db
                .set::<Item>()
                .query()
                .filter(Item::AMOUNT.eq(100_005))
                .to_list())
            .unwrap()
        });
        bench!($results, MANY, $variant, 100, {
            $w!($db
                .set::<Item>()
                .query()
                .order_by("id")
                .limit(1000)
                .to_list())
            .unwrap()
        });
        bench!($results, INSERT, $variant, WRITE, {
            $w!($db.set::<Item>().add(&item(0))).unwrap()
        });
        bench!($results, UPDATE, $variant, WRITE, {
            $w!($db.set::<Item>().update(&item(5))).unwrap()
        });
        bench!($results, CONDITIONAL, $variant, WRITE, {
            let doc = Doc {
                id: 1,
                body: "text".into(),
                version: $version,
            };
            $w!($db.set::<Doc>().update(&doc)).unwrap();
            $version += 1;
        });
        bench!($results, LOCKED, $variant, WRITE, {
            let mut tx = $w!($db.begin_transaction()).unwrap();
            let row = $w!(tx
                .set::<Item>()
                .query()
                .where_eq("id", 5)
                .for_update()
                .single())
            .unwrap();
            $w!(tx.set::<Item>().update(&row)).unwrap();
            $w!(tx.commit()).unwrap()
        });
        bench!($results, REPLACE, $variant, WRITE, {
            let mut tx = $w!($db.begin_transaction()).unwrap();
            let mut old = $w!(tx
                .set::<Record>()
                .query()
                .where_eq("slot", 1)
                .where_null("replaced_by")
                .for_update()
                .single())
            .unwrap();
            let new = Record {
                id: Uuid::new_v4(),
                slot: 1,
                replaced_by: None,
            };
            old.replaced_by = Some(new.id);
            $w!(tx.set::<Record>().update(&old)).unwrap();
            $w!(tx.set::<Record>().add(&new)).unwrap();
            $w!(tx.commit()).unwrap()
        });
    };
}

/// Stops every statement before it is sent, which leaves only Rustorm's own work.
struct Suppress;
impl QueryInterceptor for Suppress {
    fn before_query(&self, _: &QueryEvent) -> bool {
        false
    }
}

fn sync_run(results: &mut Results, config: &DbConfig, version: &mut i32) {
    let connect =
        || postgres::Client::connect(&config.to_postgres_string(), postgres::NoTls).unwrap();
    let mut version_now = *version;
    {
        let mut db = connect();
        macro_rules! text {
            ($sql:expr) => {
                $sql
            };
        }
        driver!(results, "postgres", db, ready, text, version_now);
    }
    {
        let mut db = connect();
        macro_rules! prepared {
            ($sql:expr) => {
                &db.prepare($sql).unwrap()
            };
        }
        driver!(
            results,
            "postgres, prepared",
            db,
            ready,
            prepared,
            version_now
        );
    }
    for (variant, capacity) in [
        ("rustorm sync, cache off", 0),
        ("rustorm sync, cache on", 128),
    ] {
        let mut db = DbContext::connect_with(&config.clone().statement_cache(capacity)).unwrap();
        orm!(results, variant, db, ready, version_now);
        if capacity > 0 {
            bench!(results, "insert 1000 rows", variant, 20, {
                let batch: Vec<Item> = (0..1000).map(item).collect();
                db.set::<Item>().add_range(&batch).unwrap()
            });
            db.add_interceptor(Arc::new(Suppress));
            bench!(
                results,
                "build SELECT, 4 conditions, not sent",
                variant,
                5000,
                {
                    db.set::<Item>()
                        .query()
                        .where_eq("active", true)
                        .where_gt("amount", 5i64)
                        .or(|q| q.where_eq("id", 1).where_like("name", "a%"))
                        .order_by("id")
                        .limit(10)
                        .to_list()
                        .unwrap()
                }
            );
        }
        let pool = ConnectionPool::builder().max_connections(8);
        let pool = pool
            .build(config.clone().statement_cache(capacity))
            .unwrap();
        if capacity > 0 {
            bench!(
                results,
                "pool: check out, reset, return",
                "rustorm sync",
                READ,
                drop(pool.get().unwrap())
            );
        }
        let start = Instant::now();
        let allocations = ALLOCATIONS.load(Relaxed);
        let times = std::thread::scope(|scope| {
            let work = || {
                let mut times = Vec::new();
                for _ in 0..60 {
                    let one = Instant::now();
                    pool.context().unwrap().set::<Item>().find(5).unwrap();
                    times.push(one.elapsed().as_secs_f64() * 1e6);
                }
                times
            };
            let threads: Vec<_> = (0..64).map(|_| scope.spawn(work)).collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().unwrap())
                .collect()
        });
        let allocations = ALLOCATIONS.load(Relaxed) - allocations;
        results.add(CONCURRENT, variant, times, start.elapsed(), allocations);
    }
    *version = version_now;
}
const CONCURRENT: &str = "64 callers, 8 connections: check out, read one";

async fn async_run(results: &mut Results, config: &DbConfig, version: &mut i32) {
    let connect = || async {
        let url = config.to_postgres_string();
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .unwrap();
        tokio::spawn(connection);
        client
    };
    let mut version_now = *version;
    {
        let mut db = connect().await;
        macro_rules! text {
            ($sql:expr) => {
                $sql
            };
        }
        driver!(results, "tokio-postgres", db, wait, text, version_now);
    }
    {
        let mut db = connect().await;
        macro_rules! prepared {
            ($sql:expr) => {
                &db.prepare($sql).await.unwrap()
            };
        }
        driver!(
            results,
            "tokio-postgres, prepared",
            db,
            wait,
            prepared,
            version_now
        );
    }
    for (variant, capacity) in [
        ("rustorm async, cache off", 0),
        ("rustorm async, cache on", 128),
    ] {
        let config = config.clone().statement_cache(capacity);
        let mut db = AsyncDbContext::connect_with(&config).await.unwrap();
        orm!(results, variant, db, wait, version_now);
        let builder = AsyncConnectionPool::builder;
        if capacity > 0 {
            let pool = builder()
                .max_connections(8)
                .build(config.clone())
                .await
                .unwrap();
            bench!(
                results,
                "pool: check out, return",
                "rustorm async (reset in background)",
                READ,
                drop(pool.acquire().await.unwrap())
            );
            let pool = builder()
                .max_connections(1)
                .build(config.clone())
                .await
                .unwrap();
            bench!(
                results,
                "pool: check out, reset, return",
                "rustorm async, pool of one",
                READ,
                drop(pool.acquire().await.unwrap())
            );
        }
        let pool = builder().max_connections(8).build(config).await.unwrap();
        let start = Instant::now();
        let allocations = ALLOCATIONS.load(Relaxed);
        let tasks: Vec<_> = (0..64)
            .map(|_| {
                let pool = pool.clone();
                tokio::spawn(async move {
                    let mut times = Vec::new();
                    for _ in 0..60 {
                        let one = Instant::now();
                        let mut db = pool.acquire().await.unwrap();
                        db.set::<Item>().find(5).await.unwrap();
                        drop(db);
                        times.push(one.elapsed().as_secs_f64() * 1e6);
                    }
                    times
                })
            })
            .collect();
        let mut times = Vec::new();
        for task in tasks {
            times.extend(task.await.unwrap());
        }
        let allocations = ALLOCATIONS.load(Relaxed) - allocations;
        results.add(CONCURRENT, variant, times, start.elapsed(), allocations);
        pool.close(Duration::from_secs(5)).await;
    }
    *version = version_now;
}

fn main() {
    let runs =
        std::env::var("RUSTORM_BENCH_RUNS").map_or(9, |n| n.parse().expect("RUSTORM_BENCH_RUNS"));
    let durable =
        "fsync = on\nsynchronous_commit = on\nfull_page_writes = on\nmax_connections = 100";
    let cluster = Cluster::start("bench", |_| durable.into());
    let show = |name: &str| {
        common::run_sql(&cluster.config, &format!("SHOW {name}"))
            .unwrap()
            .remove(0)
    };
    println!("{} runs. As reported by the server:", runs);
    for name in [
        "server_version",
        "fsync",
        "synchronous_commit",
        "full_page_writes",
        "wal_sync_method",
        "shared_buffers",
        "ssl",
    ] {
        println!("- {name} = {}", show(name));
    }
    println!();
    let mut db = DbContext::connect_with(&cluster.config).unwrap();
    db.ensure_created(&[Item::table_def(), Doc::table_def(), Record::table_def()])
        .unwrap();
    // `amount` is the row number divided by ten, plus an offset that later inserts never use.
    db.raw_execute(
        "INSERT INTO items (name, amount, active) SELECT 'item ' || n, 100000 + n / 10, true FROM generate_series(1, 5000) n",
        &[],
    )
    .unwrap();
    db.client()
        .batch_execute(
            "CREATE INDEX ON items (amount); INSERT INTO docs VALUES (1, 'text', 0);
             CREATE UNIQUE INDEX ON records (slot) WHERE replaced_by IS NULL;
             INSERT INTO records VALUES (gen_random_uuid(), 1, NULL); ANALYZE",
        )
        .unwrap();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut results = Results::default();
    let results = &mut results;
    let mut version = 0;
    // Alternating, so that a drift of the machine meets every variant.
    for _ in 0..runs {
        sync_run(results, &cluster.config, &mut version);
        runtime.block_on(async_run(results, &cluster.config, &mut version));
    }
    results.print();

    // What a full cache costs on the server.
    let memory = "SELECT 1 AS id, sum(used_bytes)::bigint AS amount, '' AS name, true AS active FROM pg_backend_memory_contexts";
    let used = |db: &mut DbContext| db.raw_query::<Item>(memory, &[]).unwrap()[0].amount;
    let before = used(&mut db);
    for n in 1..=128 {
        let conditions = vec!["amount > $1"; n].join(" AND ");
        let sql = format!("SELECT * FROM items WHERE id = 1 AND {conditions}");
        db.raw_query::<Item>(&sql, &[&0i64]).unwrap();
    }
    let kib = (used(&mut db) - before) / 1024;
    println!(
        "\n128 cached statements with 1 to 128 conditions use {kib} KiB in the server process."
    );
    println!("Errors: 0; any error would have stopped the program.");
}
