//! A bounded async pool shared by many tasks, with statistics and a graceful shutdown.
mod common;
use rustorm::prelude::*;
use std::time::Duration;

#[tokio::main]
async fn main() -> OrmResult<()> {
    let pool = AsyncConnectionPool::builder()
        .min_connections(1)
        .max_connections(4)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(3))
        .idle_timeout(Duration::from_secs(60))
        .max_lifetime(Duration::from_secs(30 * 60))
        .build(common::config()?)
        .await?;

    let mut tasks = Vec::new();
    for _ in 0..20 {
        let pool = pool.clone();
        tasks.push(tokio::spawn(async move {
            let mut db = pool.acquire().await?;
            db.raw_execute("SELECT pg_sleep(0.01)", &[]).await
        }));
    }
    for task in tasks {
        task.await.expect("the task does not panic")?;
    }
    println!("{:?}", pool.stats());
    println!(
        "closed cleanly: {}",
        pool.close(Duration::from_secs(5)).await
    );

    // The blocking pool has the same settings; `get()` hands out a driver
    // connection and `context()` a `DbContext`.
    Ok(())
}
