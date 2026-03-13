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
    let mut ctx = DbContext::connect(
        "Server=localhost;Port=5432;Database=RustTestDb;Username=postgres;Password=StarLab0101",
    )?;

    // ─── Immediate mode (DbSet) ─────────────────────
    println!("=== Immediate Mode ===");
    let users = ctx.set::<User>().all()?;
    for user in &users {
        println!("  User: {:?}", user);
    }

    // ─── Unit of Work mode (Change Tracking) ───────
    println!("\n=== Unit of Work Mode ===");
    ctx.add(&User { id: 0, name: "Alice".to_string() });
    ctx.add(&User { id: 0, name: "Bob".to_string() });
    println!("  {}", ctx.change_summary());
    let affected = ctx.save_changes()?;
    println!("  Saved! Rows affected: {}", affected);

    // ─── Relationships (Eager Loading) ──────────────
    println!("\n=== Relationships ===");

    // HasMany: Load each user with their posts
    match ctx.set::<User>().include_many::<Post>("user_id").all() {
        Ok(users_with_posts) => {
            for uwp in &users_with_posts {
                println!("  {:?} → {} posts", uwp.entity, uwp.related.len());
                for post in &uwp.related {
                    println!("    - {:?}", post);
                }
            }
        }
        Err(e) => println!("  include_many skipped: {}", e),
    }

    // BelongsTo: Load each post with its author
    match ctx.set::<Post>().include_one::<User>("user_id").all() {
        Ok(posts_with_author) => {
            for pwa in &posts_with_author {
                println!("  {:?} → Author: {:?}", pwa.entity, pwa.related);
            }
        }
        Err(e) => println!("  include_one skipped: {}", e),
    }

    // Include with query builder filters
    match ctx.set::<User>().query()
        .where_like("name", "%Alice%".to_string())
        .include_many::<Post>("user_id")
    {
        Ok(filtered) => {
            for f in &filtered {
                println!("  Filtered: {:?} → {} posts", f.entity, f.related.len());
            }
        }
        Err(e) => println!("  Query include skipped: {}", e),
    }

    // FK metadata inspection
    println!("\n=== FK Metadata ===");
    for fk in Post::foreign_keys() {
        println!("  Post.{} → {}.{}", fk.column, fk.referenced_table, fk.referenced_column);
    }
    println!("  User foreign keys: {:?}", User::foreign_keys());

    Ok(())
}