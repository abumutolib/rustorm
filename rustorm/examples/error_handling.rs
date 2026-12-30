//! Decide by classification, never by message text.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("err_users")]
struct User {
    #[primary_key]
    email: String,
}

fn main() -> OrmResult<()> {
    let mut db = DbContext::connect_with(&common::config()?)?;
    db.ensure_deleted(&["err_users"])?;
    db.ensure_created(&[User::table_def()])?;
    let user = User {
        email: "a@example.com".into(),
    };
    db.set::<User>().add(&user)?;

    let error = db.set::<User>().add(&user).unwrap_err();
    match error.kind() {
        ErrorKind::UniqueViolation => println!("already registered"),
        // The commit may or may not have happened: check before repeating it.
        ErrorKind::UnknownCommitOutcome => println!("look up the result first"),
        _ if error.is_retryable_transaction() => println!("run the whole transaction again"),
        _ if error.is_transient() => println!("try again later"),
        _ => println!("give up"),
    }
    // Safe to log: neither the server's message nor row values are included.
    println!("{error} (SQLSTATE {:?})", error.sqlstate());
    Ok(())
}
