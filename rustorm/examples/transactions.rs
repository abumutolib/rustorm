//! Isolation, savepoints and bounded retries.
mod common;
use rustorm::prelude::*;
use std::time::Duration;

#[derive(Debug, Clone, Entity)]
#[table("tx_accounts")]
struct Account {
    id: i32,
    balance: i64,
}

#[tokio::main]
async fn main() -> OrmResult<()> {
    let mut db = AsyncDbContext::connect_with(&common::config()?).await?;
    db.ensure_deleted(&["tx_accounts"]).await?;
    db.ensure_created(&[Account::table_def()]).await?;
    let accounts = [
        Account {
            id: 1,
            balance: 100,
        },
        Account { id: 2, balance: 0 },
    ];
    db.set::<Account>().add_range(&accounts).await?;

    let mut tx = db.begin_transaction().await?;
    {
        let mut savepoint = tx.savepoint().await?;
        savepoint.set::<Account>().remove(1).await?;
        savepoint.rollback().await?;
    }
    println!("still {} accounts", tx.set::<Account>().count().await?);
    // Dropping a transaction without `commit()` rolls it back.
    tx.commit().await?;

    let mut attempts = RetryPolicy::new(3).attempts();
    while let Err(error) = transfer(&mut db).await {
        // Repeats serialization failures and deadlocks only; anything else is returned.
        attempts.retry(error).await?;
    }
    println!(
        "{:?}",
        db.set::<Account>().query().order_by("id").to_list().await?
    );
    Ok(())
}

/// May run several times: keep side effects outside the database out of it.
async fn transfer(db: &mut AsyncDbContext) -> OrmResult<()> {
    let options = TransactionOptions::new()
        .isolation(IsolationLevel::Serializable)
        .statement_timeout(Duration::from_secs(5));
    let mut tx = db.begin_transaction_with(&options).await?;
    for (id, change) in [(1, -30), (2, 30)] {
        let mut account = tx
            .set::<Account>()
            .query()
            .where_eq("id", id)
            .single()
            .await?;
        account.balance += change;
        tx.set::<Account>().update(&account).await?;
    }
    tx.commit().await
}
