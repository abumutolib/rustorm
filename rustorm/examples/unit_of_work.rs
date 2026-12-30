//! Queue changes and write them in one transaction.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("uow_tasks")]
struct Task {
    id: i32,
    title: String,
}

fn main() -> OrmResult<()> {
    let mut db = DbContext::connect_with(&common::config()?)?;
    db.ensure_deleted(&["uow_tasks"])?;
    db.ensure_created(&[Task::table_def()])?;

    db.add(&Task {
        id: 1,
        title: "write".into(),
    });
    db.add(&Task {
        id: 2,
        title: "test".into(),
    });
    db.update(&Task {
        id: 1,
        title: "rewrite".into(),
    });
    println!("{}", db.change_summary());
    println!("{} rows written", db.save_changes()?);

    // A duplicate key: nothing of the batch is stored and the queue stays as it was.
    db.add(&Task {
        id: 3,
        title: "ship".into(),
    });
    db.add(&Task {
        id: 1,
        title: "duplicate".into(),
    });
    let error = db.save_changes().unwrap_err();
    println!("{error}; {} changes still pending", db.pending_count());
    db.discard_changes();
    println!("{} rows", db.set::<Task>().count()?);
    Ok(())
}
