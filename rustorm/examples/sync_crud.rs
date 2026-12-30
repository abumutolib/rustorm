//! Create, read, update and delete with the blocking API.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("crud_books")]
struct Book {
    #[auto_increment]
    id: i32,
    title: String,
    pages: Option<i32>,
}

fn main() -> OrmResult<()> {
    let mut db = DbContext::connect_with(&common::config()?)?;
    db.ensure_deleted(&["crud_books"])?;
    db.ensure_created(&[Book::table_def()])?;

    let book = Book {
        id: 0,
        title: "Rust".into(),
        pages: None,
    };
    let mut book = db.set::<Book>().add_returning(&book)?;
    println!("created {book:?}");

    book.pages = Some(500);
    db.set::<Book>().update(&book)?;
    println!("found {:?}", db.set::<Book>().find(book.id)?);

    let long = db
        .set::<Book>()
        .query()
        .filter(Book::PAGES.gt(100).and(Book::TITLE.like("R%")))
        .order_by(Book::TITLE.asc())
        .paginate(1, 20)
        .to_list()?;
    println!("{} long books", long.len());

    db.set::<Book>().remove(book.id)?;
    println!("{} left", db.set::<Book>().count()?);
    Ok(())
}
