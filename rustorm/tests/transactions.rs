//! Locks, isolation, retries, cancellation and unknown commit outcomes.
mod common;
use common::{eventually_async, TestDb};
use rustorm::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Entity)]
#[table("accounts")]
struct Account {
    id: i32,
    balance: i32,
}

fn setup() -> TestDb {
    let test = TestDb::new();
    test.sql("CREATE TABLE accounts (id int PRIMARY KEY, balance int NOT NULL); INSERT INTO accounts VALUES (1, 100), (2, 100)");
    test
}

async fn pool(test: &TestDb) -> AsyncConnectionPool {
    AsyncConnectionPool::builder()
        .build(test.config.clone())
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn row_locks_work_across_connections() {
    let test = setup();
    let pool = pool(&test).await;
    let (mut a, mut b) = (pool.acquire().await.unwrap(), pool.acquire().await.unwrap());
    let mut tx = a.begin_transaction().await.unwrap();
    tx.set::<Account>()
        .query()
        .where_eq("id", 1)
        .for_update()
        .single()
        .await
        .unwrap();

    let nowait = b
        .set::<Account>()
        .query()
        .where_eq("id", 1)
        .for_update()
        .nowait()
        .first()
        .await;
    let e = nowait.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::LockNotAvailable);
    assert!(e.is_timeout() && e.is_transient() && !e.is_retryable_transaction());
    let free = b
        .set::<Account>()
        .query()
        .for_update()
        .skip_locked()
        .to_list()
        .await
        .unwrap();
    assert_eq!(free.iter().map(|a| a.id).collect::<Vec<_>>(), [2]);

    let options = TransactionOptions::new().lock_timeout(Duration::from_millis(100));
    let mut tx_b = b.begin_transaction_with(&options).await.unwrap();
    let e = tx_b.set::<Account>().remove(1).await.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::LockNotAvailable);
    tx_b.rollback().await.unwrap();

    // Lock strengths: a key-share reader blocks FOR UPDATE but not FOR NO KEY UPDATE.
    tx.rollback().await.unwrap();
    let mut tx = a.begin_transaction().await.unwrap();
    tx.set::<Account>()
        .query()
        .for_key_share()
        .to_list()
        .await
        .unwrap();
    b.set::<Account>()
        .query()
        .for_no_key_update()
        .nowait()
        .to_list()
        .await
        .unwrap();
    assert!(b
        .set::<Account>()
        .query()
        .for_update()
        .nowait()
        .to_list()
        .await
        .is_err());
    tx.set::<Account>()
        .query()
        .for_share()
        .to_list()
        .await
        .unwrap();
    assert!(b
        .set::<Account>()
        .query()
        .for_no_key_update()
        .nowait()
        .to_list()
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn options_apply_to_one_transaction_only() {
    let test = setup();
    let pool = AsyncConnectionPool::builder()
        .max_connections(1)
        .build(test.config.clone())
        .await
        .unwrap();
    let show = "SELECT current_setting('transaction_isolation') || ' ' || current_setting('transaction_read_only')
        || ' ' || current_setting('statement_timeout') || ' ' || current_setting('lock_timeout')
        || ' ' || current_setting('idle_in_transaction_session_timeout')";
    for (level, name) in [
        (IsolationLevel::ReadCommitted, "read committed"),
        (IsolationLevel::RepeatableRead, "repeatable read"),
        (IsolationLevel::Serializable, "serializable"),
    ] {
        let options = TransactionOptions::new()
            .isolation(level)
            .read_only()
            .statement_timeout(Duration::from_millis(300))
            .lock_timeout(Duration::from_millis(200))
            .idle_in_transaction_timeout(Duration::from_micros(1).max(Duration::from_secs(9)));
        let mut db = pool.acquire().await.unwrap();
        let mut tx = db.begin_transaction_with(&options).await.unwrap();
        let row = tx.client().raw().query_one(show, &[]).await.unwrap();
        assert_eq!(row.get::<_, String>(0), format!("{name} on 300ms 200ms 9s"));
        assert_eq!(
            tx.set::<Account>().remove(1).await.unwrap_err().sqlstate(),
            Some("25006")
        );
        assert!(tx.commit().await.is_err());
        let row = db.client().raw().query_one(show, &[]).await.unwrap();
        assert_eq!(row.get::<_, String>(0), "read committed off 0 0 0");
    }
    let mut db = pool.acquire().await.unwrap();
    let zero = TransactionOptions::new().lock_timeout(Duration::ZERO);
    assert!(db.begin_transaction_with(&zero).await.is_err());
}

/// Two transactions each read one row and write the other: serializable forbids it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn serialization_failures_are_retried_as_a_whole() {
    let test = setup();
    let pool = pool(&test).await;
    let runs = Arc::new(AtomicU32::new(0));
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let tasks: Vec<_> = [(1, 2), (2, 1)]
        .into_iter()
        .map(|(read, write)| {
            let (pool, runs, barrier) = (pool.clone(), runs.clone(), barrier.clone());
            // Spawning also proves that the returned future is Send.
            tokio::spawn(async move {
                let mut db = pool.acquire().await.unwrap();
                let options = TransactionOptions::new().isolation(IsolationLevel::Serializable);
                let mut attempts = RetryPolicy::new(5).attempts();
                let mut first = true;
                loop {
                    runs.fetch_add(1, SeqCst);
                    let attempt = async {
                        let mut tx = db.begin_transaction_with(&options).await?;
                        let row = tx.set::<Account>().find(read).await?.unwrap();
                        if std::mem::take(&mut first) {
                            barrier.wait().await;
                        }
                        let balance = row.balance + 1;
                        let n = tx
                            .set::<Account>()
                            .update(&Account { id: write, balance })
                            .await?;
                        tx.commit().await?;
                        Ok(n)
                    };
                    match attempt.await {
                        Err(error) => attempts.retry(error).await?,
                        done => break done,
                    }
                }
            })
        })
        .collect();
    for task in tasks {
        assert_eq!(task.await.unwrap().unwrap(), 1);
    }
    assert!(runs.load(SeqCst) >= 3, "one of them had to run again");
    let mut balances = test.sql("SELECT balance FROM accounts");
    balances.sort();
    assert_eq!(
        balances,
        ["101", "102"],
        "the result equals some serial order"
    );
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn blocking_retry_is_bounded_and_selective() {
    let test = setup();
    let mut db = DbContext::connect_with(&test.config).unwrap();
    let options = TransactionOptions::new();
    let policy = RetryPolicy::new(3).backoff(Duration::from_millis(1), Duration::from_millis(5));
    let mut attempts = |code: &str| {
        let mut n = 0;
        let result = db.with_retry(&options, &policy, |tx| {
            n += 1;
            tx.set::<Account>().remove(1)?;
            tx.raw_execute(
                &format!("DO $$ BEGIN RAISE EXCEPTION USING ERRCODE = '{code}'; END $$"),
                &[],
            )
        });
        assert_eq!(result.unwrap_err().sqlstate(), Some(code));
        n
    };
    assert_eq!(attempts("40001"), 3);
    assert_eq!(attempts("40P01"), 3);
    assert_eq!(attempts("23505"), 1);
    assert_eq!(test.scalar("SELECT count(*) FROM accounts"), "2");

    // The raw closure API reports an ignored failure as well.
    let result = db.transaction(|tx| {
        tx.execute("DELETE FROM accounts", &[])?;
        let _ = tx.execute("SELECT 1/0", &[]);
        Ok(())
    });
    assert_eq!(result.unwrap_err().kind(), ErrorKind::TransactionAborted);
    db.transaction(|tx| Ok(tx.execute("DELETE FROM accounts WHERE id = 1", &[])?))
        .unwrap();
    assert_eq!(test.scalar("SELECT count(*) FROM accounts"), "1");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn deadlocks_are_reported() {
    let test = setup();
    let pool = pool(&test).await;
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let tasks: Vec<_> = [(1, 2), (2, 1)]
        .into_iter()
        .map(|(first, second)| {
            let (pool, barrier) = (pool.clone(), barrier.clone());
            tokio::spawn(async move {
                let mut db = pool.acquire().await.unwrap();
                let mut tx = db.begin_transaction().await.unwrap();
                tx.set::<Account>()
                    .update(&Account {
                        id: first,
                        balance: 0,
                    })
                    .await?;
                barrier.wait().await;
                tx.set::<Account>()
                    .update(&Account {
                        id: second,
                        balance: 0,
                    })
                    .await?;
                tx.commit().await
            })
        })
        .collect();
    let mut errors = Vec::new();
    for task in tasks {
        errors.extend(task.await.unwrap().err());
    }
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].kind(), ErrorKind::Deadlock);
    assert!(errors[0].is_retryable_transaction());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn a_dropped_transaction_releases_its_locks_at_once() {
    let test = setup();
    // Not pooled, so the rollback can only come from the transaction itself.
    let mut db = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let mut tx = db.begin_transaction().await.unwrap();
    tx.set::<Account>().remove(1).await.unwrap();
    drop(tx);
    let locks = "SELECT count(*) FROM pg_stat_activity
        WHERE datname = current_database() AND state LIKE 'idle in transaction%'";
    eventually_async("rolled back while the context is idle", || {
        test.scalar(locks) == "0"
    })
    .await;
    assert_eq!(db.set::<Account>().count().await.unwrap(), 2);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn losing_the_connection_during_commit_is_an_unknown_outcome() {
    let test = setup();
    // The client sees the same error whether or not the server committed.
    for (deliver, remaining) in [(false, "2"), (true, "1")] {
        let proxy = common::Proxy::start(&test.config, None);
        let config = proxy.config(&test.config);
        let mut db = AsyncDbContext::connect_with(&config).await.unwrap();
        proxy.lose_next_commit(deliver);
        db.remove::<Account, _>(1);
        let e = db.save_changes().await.unwrap_err();
        assert_eq!(e.kind(), ErrorKind::UnknownCommitOutcome);
        assert!(!e.is_retryable_transaction());
        // The unit of work must not be replayed by accident.
        assert_eq!(db.pending_count(), 1);
        let again = db.save_changes().await.unwrap_err();
        assert_eq!(again.kind(), ErrorKind::UnknownCommitOutcome);
        db.discard_changes();
        assert_eq!(db.save_changes().await.unwrap(), 0);
        // The server may still be busy with the commit it received.
        eventually_async("the server has finished", || {
            test.scalar("SELECT count(*) FROM accounts") == remaining
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn cancelling_save_changes_during_commit_blocks_a_replay() {
    let test = setup();
    // A deferred trigger makes COMMIT itself slow.
    test.sql(
        "CREATE FUNCTION slow() RETURNS trigger LANGUAGE plpgsql AS
            $$ BEGIN PERFORM pg_sleep(1); RETURN NULL; END $$;
         CREATE CONSTRAINT TRIGGER slow AFTER INSERT ON accounts
            DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION slow()",
    );
    let mut db = AsyncDbContext::connect_with(&test.config).await.unwrap();
    db.add(&Account { id: 3, balance: 0 });
    let cancelled = tokio::time::timeout(Duration::from_millis(400), db.save_changes()).await;
    assert!(cancelled.is_err());
    let e = db.save_changes().await.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::UnknownCommitOutcome);

    // Cancelled before the commit started: a definite rollback, safe to repeat.
    db.discard_changes();
    test.sql("DROP TRIGGER slow ON accounts");
    let mut blocker = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let mut tx = blocker.begin_transaction().await.unwrap();
    tx.set::<Account>()
        .query()
        .for_update()
        .to_list()
        .await
        .unwrap();
    db.update(&Account { id: 1, balance: 5 });
    assert!(
        tokio::time::timeout(Duration::from_millis(300), db.save_changes())
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    assert_eq!(db.save_changes().await.unwrap(), 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn concurrent_runners_apply_each_migration_once() {
    let test = TestDb::new();
    let tasks: Vec<_> = (0..8)
        .map(|i| {
            let config = test.config.clone();
            tokio::spawn(async move {
                let mut db = AsyncDbContext::connect_with(&config).await.unwrap();
                let raw = |sql: &str| vec![MigrationOp::RawSql(sql.into())];
                let mut list = vec![
                    Migration::new(1, "a", raw("CREATE TABLE a (x int)")).allow_raw_sql(),
                    Migration::new(2, "b", raw("INSERT INTO a SELECT 1 FROM pg_sleep(0.05)"))
                        .allow_raw_sql(),
                ];
                if i % 2 == 0 {
                    // Half of them take the session-lock path.
                    list[1] = list[1].clone().non_transactional();
                }
                db.migrator().run(&list).await.unwrap()
            })
        })
        .collect();
    let mut applied = Vec::new();
    for task in tasks {
        applied.extend(task.await.unwrap());
    }
    applied.sort();
    assert_eq!(applied, [1, 2]);
    assert_eq!(test.scalar("SELECT count(*) FROM a"), "1");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn a_blocked_migration_runner_gives_up() {
    let test = TestDb::new();
    let mut other = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let key = 0x72_7573_746f_726di64;
    other
        .raw_execute("SELECT pg_advisory_lock($1)", &[&key])
        .await
        .unwrap();
    let mut db = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let one = Migration::new(1, "a", vec![]);
    for migration in [one.clone(), one.non_transactional()] {
        let mut migrator = db.migrator().lock_timeout(Duration::from_millis(100));
        let e = migrator.run(&[migration]).await.unwrap_err();
        assert_eq!(e.kind(), ErrorKind::LockNotAvailable);
    }
    let row = db
        .client()
        .raw()
        .query_one("SHOW lock_timeout", &[])
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "0");
}

/// A waiting runner must not hold a snapshot, or `CONCURRENTLY` waits for it forever.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn concurrent_runners_build_an_index_concurrently() {
    let test = TestDb::new();
    let tasks: Vec<_> = (0..6)
        .map(|_| {
            let config = test.config.clone();
            tokio::spawn(async move {
                let mut db = AsyncDbContext::connect_with(&config).await?;
                let raw = |sql: &str| MigrationOp::RawSql(sql.into());
                let list = [
                    Migration::new(
                        1,
                        "a",
                        vec![raw("CREATE TABLE a AS SELECT generate_series(1, 200000) x")],
                    )
                    .allow_raw_sql(),
                    Migration::new(2, "i", vec![raw("CREATE INDEX CONCURRENTLY a_x ON a (x)")])
                        .non_transactional()
                        .allow_raw_sql(),
                ];
                db.migrator().run(&list).await
            })
        })
        .collect();
    let mut applied = Vec::new();
    for task in tasks {
        applied.extend(task.await.unwrap().unwrap());
    }
    applied.sort();
    assert_eq!(applied, [1, 2]);
    let valid = "SELECT indisvalid FROM pg_index WHERE indexrelid = 'a_x'::regclass";
    assert_eq!(test.scalar(valid), "t");
}

/// Finding R-8 of the review: a migration cancelled outside a transaction left the advisory
/// lock on its session, and the next run on it took the lock twice but released it once.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn a_cancelled_migration_does_not_keep_the_lock() {
    let test = TestDb::new();
    let mut db = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let slow = MigrationOp::RawSql("SELECT pg_sleep(1)".into());
    let slow = Migration::new(1, "slow", vec![slow])
        .non_transactional()
        .allow_raw_sql();
    let mut migrator = db.migrator();
    let run = migrator.run(std::slice::from_ref(&slow));
    let cancelled = tokio::time::timeout(Duration::from_millis(400), run).await;
    assert!(cancelled.is_err());
    let locks = "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory'
        AND database = (SELECT oid FROM pg_database WHERE datname = current_database())";
    assert_eq!(test.scalar(locks), "1", "cancelled while it held the lock");

    let quick = Migration::new(1, "quick", vec![]).non_transactional();
    assert_eq!(db.migrator().run(&[quick]).await.unwrap(), [1]);
    assert_eq!(test.scalar(locks), "0");
    // Another runner is not blocked, although the first session is still open.
    let mut other = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let next = [
        Migration::new(1, "quick", vec![]).non_transactional(),
        Migration::new(2, "next", vec![]),
    ];
    let mut migrator = other.migrator().lock_timeout(Duration::from_millis(500));
    assert_eq!(migrator.run(&next).await.unwrap(), [2]);
}
