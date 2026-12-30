//! Create, read, update and delete with the async API.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("async_crud_books")]
struct Book {
    #[auto_increment]
    id: i32,
    title: String,
    pages: Option<i32>,
}

#[tokio::main]
async fn main() -> OrmResult<()> {
    let mut db = AsyncDbContext::connect_with(&common::config()?).await?;
    db.ensure_deleted(&["async_crud_books"]).await?;
    db.ensure_created(&[Book::table_def()]).await?;

    let book = Book {
        id: 0,
        title: "Rust".into(),
        pages: None,
    };
    let mut book = db.set::<Book>().add_returning(&book).await?;
    println!("created {book:?}");

    book.pages = Some(500);
    db.set::<Book>().update(&book).await?;
    println!("found {:?}", db.set::<Book>().find(book.id).await?);

    let long = db
        .set::<Book>()
        .query()
        .filter(Book::PAGES.gt(100).and(Book::TITLE.like("R%")))
        .order_by(Book::TITLE.asc())
        .paginate(1, 20)
        .to_list()
        .await?;
    println!("{} long books", long.len());

    db.set::<Book>().remove(book.id).await?;
    println!("{} left", db.set::<Book>().count().await?);
    Ok(())
}
