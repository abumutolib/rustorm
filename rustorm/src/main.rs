use rustorm::prelude::*;
use std::sync::Arc;
use std::time::Duration;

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

/// Entity with soft-delete support — uses `is_deleted` flag instead of hard DELETE.
#[derive(Debug, Entity)]
#[table("articles")]
#[soft_delete]
struct Article {
    #[primary_key]
    #[auto_increment]
    id: i32,
    title: String,
    is_deleted: bool,
}

/// Entity with optimistic concurrency — `version` auto-increments on UPDATE.
#[derive(Debug, Entity)]
#[table("products")]
struct Product {
    #[primary_key]
    #[auto_increment]
    id: i32,
    name: String,
    price: f64,
    #[row_version]
    version: i32,
}

/// Database seeder — populates initial data.
struct AppSeeder;
impl DbSeeder for AppSeeder {
    fn seed(ctx: &mut DbContext) -> OrmResult<()> {
        ctx.set::<User>().add(&User {
            id: 0,
            name: "Admin".to_string(),
        })?;
        ctx.set::<User>().add(&User {
            id: 0,
            name: "Guest".to_string(),
        })?;
        Ok(())
    }
}

fn main() -> OrmResult<()> {
    let mut ctx = DbContext::connect(
        "Server=localhost;Port=5432;Database=RustTestDb;Username=postgres;Password=StarLab0101",
    )?;

    // ─── Query Interceptors & Logging ───────────────────
    println!("=== Interceptors & Logging ===");
    ctx.add_interceptor(Arc::new(PrintLogger));
    ctx.add_interceptor(Arc::new(SlowQueryLogger {
        threshold: Duration::from_millis(100),
    }));
    println!("  Added PrintLogger and SlowQueryLogger interceptors");

    // ─── Migrations ─────────────────────────────────────
    println!("\n=== Migrations ===");
    let tables = vec![
        User::table_def(),
        Post::table_def(),
        Article::table_def(),
        Product::table_def(),
    ];
    let result = ctx.migrate(&tables)?;
    println!("  {}", result);

    // ─── Seeding ────────────────────────────────────────
    println!("\n=== Seeding ===");
    ctx.seed::<AppSeeder>()?;
    println!("  Seed data applied");

    // ─── Soft Delete ────────────────────────────────────
    println!("\n=== Soft Delete ===");

    // Add articles
    ctx.set::<Article>().add(&Article {
        id: 0,
        title: "Article 1".into(),
        is_deleted: false,
    })?;
    ctx.set::<Article>().add(&Article {
        id: 0,
        title: "Article 2".into(),
        is_deleted: false,
    })?;

    // Soft-delete Article 1 (sets is_deleted = true, NOT a real DELETE)
    let articles_before: Vec<Article> = ctx.set::<Article>().all()?;
    println!("  Articles before soft-delete: {}", articles_before.len());

    if let Some(article) = articles_before.first() {
        ctx.set::<Article>().remove(article.id)?;
        println!("  Soft-deleted article id={}", article.id);
    }

    let articles_after: Vec<Article> = ctx.set::<Article>().all()?;
    println!(
        "  Articles after soft-delete (filtered): {}",
        articles_after.len()
    );

    // Query including soft-deleted rows
    let all_articles = ctx.set::<Article>().with_deleted().to_list()?;
    println!("  All articles (including deleted): {}", all_articles.len());

    // Restore a soft-deleted article
    if let Some(article) = articles_before.first() {
        ctx.set::<Article>().restore(article.id)?;
        println!("  Restored article id={}", article.id);
    }

    // ─── Optimistic Concurrency ─────────────────────────
    println!("\n=== Optimistic Concurrency ===");

    ctx.set::<Product>().add(&Product {
        id: 0,
        name: "Widget".into(),
        price: 9.99,
        version: 0,
    })?;

    let products = ctx.set::<Product>().all()?;
    if let Some(product) = products.first() {
        // This update succeeds — version matches
        let updated = Product {
            id: product.id,
            name: "Widget Pro".into(),
            price: 19.99,
            version: product.version,
        };
        match ctx.set::<Product>().update(&updated) {
            Ok(rows) => println!("  Update succeeded: {} row(s)", rows),
            Err(e) => println!("  Update error: {}", e),
        }

        // This update fails — version is stale (0 != 1 in DB)
        let stale = Product {
            id: product.id,
            name: "Widget Ultra".into(),
            price: 29.99,
            version: product.version, // stale version!
        };
        match ctx.set::<Product>().update(&stale) {
            Ok(rows) => println!("  Stale update: {} row(s)", rows),
            Err(OrmError::Concurrency(msg)) => println!("  Concurrency detected: {}", msg),
            Err(e) => println!("  Other error: {}", e),
        }
    }

    // ─── Global Query Filters ───────────────────────────
    println!("\n=== Global Query Filters ===");
    let all_users = ctx.set::<User>().all()?;
    println!("  Users (no filter): {}", all_users.len());

    ctx.add_global_filter::<User>("name != 'Guest'");
    let filtered = ctx.set::<User>().all()?;
    println!("  Users (filtered: no Guest): {}", filtered.len());

    ctx.clear_global_filters::<User>();

    // ─── Explicit Transactions ──────────────────────────
    println!("\n=== Explicit Transactions ===");
    ctx.transaction(|tx| {
        tx.execute("INSERT INTO users (name) VALUES ($1)", &[&"TxUser1"])?;
        tx.execute("INSERT INTO users (name) VALUES ($1)", &[&"TxUser2"])?;
        Ok(())
    })?;
    println!("  Transaction committed with 2 users");

    // ─── Connection Pool ────────────────────────────────
    println!("\n=== Connection Pool ===");
    let config = DbConfig::from_connection_string(
        "Server=localhost;Port=5432;Database=RustTestDb;Username=postgres;Password=StarLab0101",
    )?;
    let pool = ConnectionPool::new(config, 5)?;
    println!(
        "  Pool created: max={}, total={}, idle={}",
        pool.max_size(),
        pool.total_count(),
        pool.idle_count()
    );

    {
        let mut conn = pool.get()?;
        let rows = conn.client().query("SELECT COUNT(*) FROM users", &[])?;
        let count: i64 = rows[0].get(0);
        println!("  Pooled query: {} users", count);
    } // connection returns to pool

    println!("  After return: idle={}", pool.idle_count());

    // ─── Unit of Work with Concurrency ──────────────────
    println!("\n=== Unit of Work ===");
    ctx.clear_interceptors(); // quiet mode
    ctx.add(&User {
        id: 0,
        name: "UoW_Alice".to_string(),
    });
    ctx.add(&User {
        id: 0,
        name: "UoW_Bob".to_string(),
    });
    println!("  {}", ctx.change_summary());
    let affected = ctx.save_changes()?;
    println!("  Saved! Rows affected: {}", affected);

    // ─── Schema Inspection ──────────────────────────────
    println!("\n=== Schema Inspection ===");
    println!(
        "  Article (soft_delete): column={:?}",
        Article::soft_delete_column()
    );
    println!(
        "  Product (row_version): column={:?}",
        Product::row_version_column()
    );

    Ok(())
}
