//! Eager loading in two statements, whatever the number of parents.
mod common;
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("rel_authors")]
struct Author {
    id: i32,
    name: String,
}

#[derive(Debug, Clone, Entity)]
#[table("rel_posts")]
struct Post {
    id: i32,
    #[foreign_key("rel_authors", "id")]
    author_id: i32,
    title: String,
}

fn main() -> OrmResult<()> {
    let mut db = DbContext::connect_with(&common::config()?)?;
    db.ensure_deleted(&["rel_authors", "rel_posts"])?;
    db.ensure_created(&[Author::table_def(), Post::table_def()])?;
    db.add(&Author {
        id: 1,
        name: "Ann".into(),
    });
    db.add(&Author {
        id: 2,
        name: "Bob".into(),
    });
    db.add(&Post {
        id: 1,
        author_id: 1,
        title: "Hello".into(),
    });
    db.add(&Post {
        id: 2,
        author_id: 1,
        title: "World".into(),
    });
    db.save_changes()?;

    for author in db
        .set::<Author>()
        .query()
        .order_by("id")
        .include_many::<Post>("author_id")?
    {
        println!(
            "{} wrote {} posts",
            author.entity.name,
            author.related.len()
        );
    }
    for post in db
        .set::<Post>()
        .query()
        .order_by("id")
        .include_one::<Author>("author_id")?
    {
        println!(
            "{} by {:?}",
            post.entity.title,
            post.related.map(|a| a.name)
        );
    }
    Ok(())
}
