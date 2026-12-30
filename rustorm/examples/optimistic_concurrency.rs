//! `#[row_version]` conflicts and an atomic conditional update.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("oc_documents")]
struct Document {
    id: i32,
    body: String,
    #[row_version]
    version: i32,
}

fn main() -> OrmResult<()> {
    let mut db = DbContext::connect_with(&common::config()?)?;
    db.ensure_deleted(&["oc_documents"])?;
    db.ensure_created(&[Document::table_def()])?;
    let original = Document {
        id: 1,
        body: "draft".into(),
        version: 0,
    };
    db.set::<Document>().add(&original)?;

    let edited = Document {
        body: "mine".into(),
        ..original.clone()
    };
    db.set::<Document>().update(&edited)?;
    // `original` still says version 0.
    match db.set::<Document>().update(&original) {
        Err(e) if e.is_concurrency_conflict() => println!("somebody was faster, reload and retry"),
        other => println!("unexpected: {other:?}"),
    }

    // Compare-and-swap in one statement: 1 row for the winner, 0 for everybody else.
    let changed = db
        .set::<Document>()
        .query()
        .where_eq("id", 1)
        .where_eq("body", "mine")
        .update(|set| set.set("body", "published"))?;
    println!("changed {changed} row(s)");
    Ok(())
}
