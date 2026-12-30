//! SQL the query builder does not cover. Values are always bound as parameters.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Entity)]
#[table("not_a_table")]
struct Numbered {
    id: i32,
    name: String,
}

#[tokio::main]
async fn main() -> OrmResult<()> {
    let mut db = AsyncDbContext::connect_with(&common::config()?).await?;
    let sql = "SELECT n AS id, 'row ' || n AS name FROM generate_series($1::int, $2::int) n";
    let rows = db.raw_query::<Numbered>(sql, &[&1, &3]).await?;
    println!("{rows:?}");

    // The driver itself, for everything else.
    let row = db.client().raw().query_one("SELECT version()", &[]).await?;
    println!("{}", row.get::<_, String>(0));
    Ok(())
}
