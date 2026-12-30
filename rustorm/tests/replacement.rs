//! 100 concurrent requests try to replace the same record.
//!
//! The guarantees come from the database: a unique operation id, a unique
//! `replaces` reference and one transaction. Two pools stand for two
//! independent application instances.
mod common;
use common::{eventually_async, TestDb};
use rustorm::prelude::*;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Entity)]
#[table("record_versions")]
struct RecordVersion {
    #[primary_key]
    id: Uuid,
    payload: String,
    replaced: bool,
    #[row_version]
    version: i32,
}

#[derive(Debug, Clone, Entity)]
#[table("record_replacements")]
struct RecordReplacement {
    #[primary_key]
    old_id: Uuid,
    #[foreign_key("record_versions", "id")]
    new_id: Uuid,
}

#[derive(Debug, Clone, Entity)]
#[table("operation_receipts")]
struct OperationReceipt {
    #[primary_key]
    operation_id: Uuid,
    new_id: Uuid,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Replaced(Uuid),
    /// This operation id was already carried out.
    Repeated(Uuid),
    /// Another operation replaced the record.
    AlreadyReplaced,
}

async fn replace(
    pool: &AsyncConnectionPool,
    old_id: Uuid,
    operation_id: Uuid,
) -> OrmResult<Outcome> {
    let mut db = pool.acquire().await?;
    let options = TransactionOptions::new()
        .lock_timeout(Duration::from_secs(20))
        .statement_timeout(Duration::from_secs(25));
    let mut tx = db.begin_transaction_with(&options).await?;
    let old = tx
        .set::<RecordVersion>()
        .query()
        .where_eq("id", old_id)
        .for_update()
        .single()
        .await?;
    if let Some(receipt) = tx.set::<OperationReceipt>().find(operation_id).await? {
        return Ok(Outcome::Repeated(receipt.new_id));
    }
    if old.replaced {
        return Ok(Outcome::AlreadyReplaced);
    }
    let new = RecordVersion {
        id: Uuid::new_v4(),
        payload: format!("{}+", old.payload),
        replaced: false,
        version: 0,
    };
    tx.set::<RecordVersion>().add(&new).await?;
    tx.set::<RecordVersion>()
        .update(&RecordVersion {
            replaced: true,
            ..old
        })
        .await?;
    tx.set::<RecordReplacement>()
        .add(&RecordReplacement {
            old_id,
            new_id: new.id,
        })
        .await?;
    tx.set::<OperationReceipt>()
        .add(&OperationReceipt {
            operation_id,
            new_id: new.id,
        })
        .await?;
    tx.commit().await?;
    Ok(Outcome::Replaced(new.id))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn exactly_one_replacement_wins() {
    let test = TestDb::new();
    let mut pools = Vec::new();
    for _ in 0..2 {
        let pool = AsyncConnectionPool::builder()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(20))
            .build(test.config.clone())
            .await
            .unwrap();
        pools.push(pool);
    }
    let old_id = Uuid::new_v4();
    {
        let mut db = pools[0].acquire().await.unwrap();
        let tables = [
            RecordVersion::table_def(),
            RecordReplacement::table_def(),
            OperationReceipt::table_def(),
        ];
        db.ensure_created(&tables).await.unwrap();
        let old = RecordVersion {
            id: old_id,
            payload: "a".into(),
            replaced: false,
            version: 0,
        };
        db.set::<RecordVersion>().add(&old).await.unwrap();
    }

    // 80 distinct operations, 20 of which are sent twice. A tenth is cancelled midway.
    let operations: Vec<Uuid> = (0..80).map(|_| Uuid::new_v4()).collect();
    let tasks: Vec<_> = (0..100usize)
        .map(|i| {
            let (pool, operation) = (pools[i % 2].clone(), operations[i % 80]);
            tokio::spawn(async move {
                let limit = if i % 10 == 9 { 5 } else { 30_000 };
                let work = replace(&pool, old_id, operation);
                (
                    operation,
                    tokio::time::timeout(Duration::from_millis(limit), work).await,
                )
            })
        })
        .collect();
    let mut winners = Vec::new();
    let mut repeated = Vec::new();
    for task in tasks {
        match task.await.unwrap() {
            (operation, Ok(Ok(Outcome::Replaced(id)))) => winners.push((operation, id)),
            (operation, Ok(Ok(Outcome::Repeated(id)))) => repeated.push((operation, id)),
            (_, Ok(Ok(Outcome::AlreadyReplaced)) | Err(_)) => {}
            (_, Ok(Err(e))) => panic!("undocumented error {e}"),
        }
    }
    // A cancelled request may have won without anyone seeing the answer.
    assert!(winners.len() <= 1, "{winners:?}");
    let stored = test.scalar("SELECT operation_id || ' ' || new_id FROM operation_receipts");
    for (operation, id) in winners.iter().chain(&repeated) {
        assert_eq!(stored, format!("{operation} {id}"));
    }
    assert_eq!(test.scalar("SELECT count(*) FROM record_versions"), "2");
    assert_eq!(
        test.scalar("SELECT count(*) FROM record_versions WHERE replaced AND version = 1"),
        "1"
    );
    assert_eq!(test.scalar("SELECT count(*) FROM record_replacements"), "1");
    assert_eq!(test.scalar("SELECT count(*) FROM operation_receipts"), "1");

    for pool in &pools {
        eventually_async("every connection came back", || pool.stats().in_use == 0).await;
        assert_eq!(pool.stats().acquire_timeouts, 0);
        let mut all = Vec::new();
        for _ in 0..8 {
            let mut db = pool.acquire().await.unwrap();
            db.raw_execute("SELECT 1", &[]).await.unwrap();
            all.push(db);
        }
    }
    // Sending the winning operation again reports the original result.
    let winner: Vec<Uuid> = stored.split(' ').map(|s| s.parse().unwrap()).collect();
    let again = replace(&pools[1], old_id, winner[0]).await.unwrap();
    assert_eq!(again, Outcome::Repeated(winner[1]));
}
