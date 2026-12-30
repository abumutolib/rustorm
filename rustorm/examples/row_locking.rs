//! Two workers take different jobs from one queue with `FOR UPDATE SKIP LOCKED`.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("lock_jobs")]
struct Job {
    id: i32,
    done: bool,
}

#[tokio::main]
async fn main() -> OrmResult<()> {
    let config = common::config()?;
    let mut first = AsyncDbContext::connect_with(&config).await?;
    let mut second = AsyncDbContext::connect_with(&config).await?;
    first.ensure_deleted(&["lock_jobs"]).await?;
    first.ensure_created(&[Job::table_def()]).await?;
    let jobs: Vec<Job> = (1..=3).map(|id| Job { id, done: false }).collect();
    first.set::<Job>().add_range(&jobs).await?;

    let mut a = first.begin_transaction().await?;
    let mut b = second.begin_transaction().await?;
    for (name, tx) in [("a", &mut a), ("b", &mut b)] {
        let job = tx
            .set::<Job>()
            .query()
            .where_eq("done", false)
            .order_by("id")
            .for_update()
            .skip_locked()
            .first()
            .await?;
        println!("worker {name} took {job:?}");
        if let Some(job) = job {
            tx.set::<Job>().update(&Job { done: true, ..job }).await?;
        }
    }
    a.commit().await?;
    b.commit().await?;
    Ok(())
}
