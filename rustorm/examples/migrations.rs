//! Versioned migrations: preview, apply, inspect and undo.
mod common;
use rustorm::prelude::*;

fn migrations() -> Vec<Migration> {
    let sql = |text: &str| vec![MigrationOp::RawSql(text.into())];
    vec![
        Migration::new(
            1,
            "create notes",
            sql("CREATE TABLE mig_notes (id int PRIMARY KEY, body text)"),
        )
        .down(sql("DROP TABLE mig_notes"))
        // Raw SQL is not inspected: this says that somebody reviewed it.
        .allow_raw_sql(),
        // CREATE INDEX CONCURRENTLY cannot run inside a transaction.
        Migration::new(
            2,
            "index notes",
            sql("CREATE INDEX CONCURRENTLY mig_notes_body ON mig_notes (body)"),
        )
        .down(sql("DROP INDEX mig_notes_body"))
        .non_transactional()
        .allow_raw_sql(),
    ]
}

fn main() -> OrmResult<()> {
    let mut db = DbContext::connect_with(&common::config()?)?;
    let list = migrations();
    for operation in db.migrator().dry_run(&list)? {
        println!("planned {operation}");
    }
    // Safe to call from every application instance at start: runners wait for each other.
    println!("applied {:?}", db.migrator().run(&list)?);
    for status in db.migrator().status(&list)? {
        println!("{status:?}");
    }
    while let Some(version) = db.migrator().rollback_last(&list)? {
        println!("undid {version}");
    }
    Ok(())
}
