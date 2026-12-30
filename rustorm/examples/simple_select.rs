mod common;
use rustorm::prelude::*;

#[derive(Debug, Entity)]
#[table("users")]
struct User {
    #[primary_key]
    #[auto_increment]
    id: i32,
    name: String,
}

#[derive(Debug, Entity)]
#[table("posts")]
struct Post {
    #[primary_key]
    #[auto_increment]
    id: i32,
    #[foreign_key("users", "id")]
    user_id: i32,
    title: String,
}

fn main() -> OrmResult<()> {
    let mut ctx = DbContext::connect_with(&common::config()?)?;
    ctx.ensure_created(&[User::table_def(), Post::table_def()])?;

    // ─── Basic CRUD ──────────────────────────────

    // Get all users
    let users = ctx.set::<User>().all()?;
    for user in &users {
        println!("id: {}, name: {}", user.id, user.name);
    }

    // Find by ID
    if let Some(user) = ctx.set::<User>().find(1)? {
        println!("Found: {:?}", user);
    }

    // Insert single
    let new_user = User {
        id: 0,
        name: "Test User".to_string(),
    };
    ctx.set::<User>().add(&new_user)?;
    println!("Inserted new user");

    // Insert batch
    let batch = vec![
        User {
            id: 0,
            name: "Batch User 1".to_string(),
        },
        User {
            id: 0,
            name: "Batch User 2".to_string(),
        },
    ];
    let inserted = ctx.set::<User>().add_range(&batch)?;
    println!("Batch inserted {} users", inserted);

    // Update
    let user = User {
        id: 1,
        name: "Updated Name".to_string(),
    };
    ctx.set::<User>().update(&user)?;
    println!("Updated user");

    // Delete single
    ctx.set::<User>().remove(99)?;
    println!("Deleted user 99 (if existed)");

    // Delete batch
    ctx.set::<User>().remove_range(&[97, 98])?;
    println!("Batch deleted users 97, 98");

    // ─── Query Builder (LINQ-like) ───────────────

    // Filtered query with ordering and pagination
    let page = ctx
        .set::<User>()
        .query()
        .where_like("name", "%User%".to_string())
        .order_by("name")
        .paginate(1, 5)
        .to_list()?;
    println!("Page 1 of users matching '%User%': {:?}", page);

    // First match
    let first = ctx
        .set::<User>()
        .query()
        .where_eq("name", "Test User".to_string())
        .first()?;
    println!("First 'Test User': {:?}", first);

    // OR conditions
    let or_result = ctx
        .set::<User>()
        .query()
        .or(|q| {
            q.where_eq("name", "Alice".to_string())
                .where_eq("name", "Bob".to_string())
        })
        .to_list()?;
    println!("Alice or Bob: {:?}", or_result);

    // Check existence
    let exists = ctx.set::<User>().query().where_eq("id", 1).any()?;
    println!("User 1 exists: {}", exists);

    // Aggregations
    let total = ctx.set::<User>().query().count()?;
    println!("Total users: {}", total);

    let max_id = ctx.set::<User>().query().max("id")?;
    println!("Max id: {:?}", max_id);

    let min_id = ctx.set::<User>().query().min("id")?;
    println!("Min id: {:?}", min_id);

    // ─── Relationships (Eager Loading) ───────────

    // HasMany: Load users with their posts
    println!("\n=== Relationships ===");
    match ctx.set::<User>().include_many::<Post>("user_id").all() {
        Ok(result) => {
            for r in &result {
                println!("User {:?} has {} posts", r.entity, r.related.len());
            }
        }
        Err(e) => println!("include_many: {}", e),
    }

    // BelongsTo: Load posts with their author
    match ctx.set::<Post>().include_one::<User>("user_id").all() {
        Ok(result) => {
            for r in &result {
                println!("Post {:?} by {:?}", r.entity, r.related);
            }
        }
        Err(e) => println!("include_one: {}", e),
    }

    // Find single user with posts
    match ctx.set::<User>().include_many::<Post>("user_id").find(1) {
        Ok(Some(r)) => println!("User 1: {:?}, posts: {:?}", r.entity, r.related),
        Ok(None) => println!("User 1 not found"),
        Err(e) => println!("find with include: {}", e),
    }

    // Include with filters via QueryBuilder
    match ctx
        .set::<User>()
        .query()
        .where_like("name", "%Alice%".to_string())
        .include_many::<Post>("user_id")
    {
        Ok(result) => {
            for r in &result {
                println!("Filtered: {:?} → {} posts", r.entity, r.related.len());
            }
        }
        Err(e) => println!("query include: {}", e),
    }

    // FK metadata
    println!("\nFK Metadata:");
    for fk in Post::foreign_keys() {
        println!(
            "  Post.{} → {}.{}",
            fk.column, fk.referenced_table, fk.referenced_column
        );
    }

    Ok(())
}
