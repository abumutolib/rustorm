# Rustorm — Entity Framework-Style ORM for Rust

A full-featured ORM for PostgreSQL inspired by Entity Framework Core and LINQ, built entirely in Rust.

## Table of Contents

- [Getting Started](#getting-started)
- [Defining Entities](#defining-entities)
- [Connecting to the Database](#connecting-to-the-database)
- [CRUD Operations (Immediate Mode)](#crud-operations-immediate-mode)
- [Query Builder (LINQ-Style)](#query-builder-linq-style)
- [Unit of Work (Change Tracking)](#unit-of-work-change-tracking)
- [Relationships & Eager Loading](#relationships--eager-loading)
- [Migrations & Schema Management](#migrations--schema-management)
- [Soft Delete](#soft-delete)
- [Optimistic Concurrency](#optimistic-concurrency)
- [Global Query Filters](#global-query-filters)
- [Query Interceptors & Logging](#query-interceptors--logging)
- [Connection Pool](#connection-pool)
- [Explicit Transactions](#explicit-transactions)
- [Database Seeding](#database-seeding)
- [Raw SQL](#raw-sql)
- [Error Handling](#error-handling)
- [Full Example](#full-example)

---

## Getting Started

### Add to Cargo.toml

```toml
[dependencies]
rustorm = { path = "../rustorm" }
rustorm-macros = { path = "../rustorm-macros" }
```

> **Note:** Rustorm uses `postgres = "0.19"` under the hood. You only need to add `rustorm` as a dependency.

### Import the Prelude

```rust
use rustorm::prelude::*;
```

This brings in all commonly used types: `Entity`, `DbContext`, `DbSet`, `DbConfig`, `QueryBuilder`, `OrmError`, `OrmResult`, etc.

---

## Defining Entities

Use `#[derive(Entity)]` to map a Rust struct to a database table. The derive macro auto-generates the `Entity` trait implementation.

### Basic Entity

```rust
use rustorm::prelude::*;

#[derive(Entity, Clone, Debug)]
#[table("users")]
struct User {
    #[primary_key]
    #[auto_increment]
    id: i32,
    name: String,
    email: String,
}
```

### Derive Attributes Reference

| Attribute | Level | Description |
|---|---|---|
| `#[table("name")]` | Struct | Sets the database table name. Default: snake_case struct name + "s" (e.g., `User` → `users`) |
| `#[primary_key]` | Field | Marks the primary key column. Default: field named `id` |
| `#[auto_increment]` | Field | Excludes field from INSERT (DB generates value via SERIAL) |
| `#[column("name")]` | Field | Sets a custom column name. Default: field name as-is |
| `#[foreign_key("table", "column")]` | Field | Declares a foreign key relationship |
| `#[soft_delete]` | Struct | Enables soft delete using `is_deleted` column |
| `#[soft_delete("column")]` | Struct | Enables soft delete using a custom column name |
| `#[row_version]` | Field | Enables optimistic concurrency on this field |

### Type Mappings

| Rust Type | PostgreSQL Type |
|---|---|
| `i16` | `SMALLINT` (or `SMALLSERIAL` with `#[auto_increment]`) |
| `i32` | `INTEGER` (or `SERIAL` with `#[auto_increment]`) |
| `i64` | `BIGINT` (or `BIGSERIAL` with `#[auto_increment]`) |
| `f32` | `REAL` |
| `f64` | `DOUBLE PRECISION` |
| `bool` | `BOOLEAN` |
| `String` | `TEXT` |
| `Vec<u8>` | `BYTEA` |
| `Option<T>` | Nullable version of T |

### Entity with Relationships

```rust
#[derive(Entity, Clone, Debug)]
#[table("posts")]
struct Post {
    #[primary_key]
    #[auto_increment]
    id: i32,
    title: String,
    body: String,
    #[foreign_key("users", "id")]
    user_id: i32,
}
```

---

## Connecting to the Database

### EF-Style Connection String

```rust
let mut ctx = DbContext::connect(
    "Server=localhost;Port=5432;Database=mydb;Username=postgres;Password=secret"
)?;
```

Supported key aliases:
- `Server` / `Host`
- `Port`
- `Database` / `Db`
- `Username` / `User` / `Uid`
- `Password` / `Pwd`

### Raw PostgreSQL Connection String

```rust
let mut ctx = DbContext::connect_raw(
    "host=localhost port=5432 dbname=mydb user=postgres password=secret"
)?;
```

### Using DbConfig

```rust
let config = DbConfig::new("localhost", 5432, "mydb", "postgres", "secret");
let mut ctx = DbContext::connect_with(&config)?;
```

### From an Existing Client (e.g., from a Connection Pool)

```rust
let client = pool.take()?;
let mut ctx = DbContext::from_client(client)?;
```

---

## CRUD Operations (Immediate Mode)

Use `ctx.set::<T>()` to get a `DbSet<T>` — operations execute **immediately**.

### Insert

```rust
let user = User { id: 0, name: "Alice".into(), email: "alice@example.com".into() };
ctx.set::<User>().add(&user)?;
```

### Insert Multiple

```rust
let users = vec![
    User { id: 0, name: "Bob".into(), email: "bob@example.com".into() },
    User { id: 0, name: "Carol".into(), email: "carol@example.com".into() },
];
ctx.set::<User>().add_range(&users)?;
```

### Find by Primary Key

```rust
let user = ctx.set::<User>().find(1)?;
match user {
    Some(u) => println!("Found: {}", u.name),
    None    => println!("Not found"),
}
```

### Get All

```rust
let users = ctx.set::<User>().all()?;
for u in &users {
    println!("{}: {}", u.id, u.name);
}
```

### Update

```rust
let mut user = ctx.set::<User>().find(1)?.unwrap();
user.name = "Alice Smith".into();
ctx.set::<User>().update(&user)?;
```

### Delete

```rust
ctx.set::<User>().remove(1)?;
```

### Delete Multiple

```rust
ctx.set::<User>().remove_range(&[2, 3, 4])?;
```

### Count

```rust
let total = ctx.set::<User>().count()?;
println!("Total users: {}", total);
```

---

## Query Builder (LINQ-Style)

Access the query builder via `ctx.set::<T>().query()`. All methods are chainable.

### Basic Filtering

```rust
let users = ctx.set::<User>().query()
    .where_eq("name", "Alice".to_string())
    .to_list()?;
```

### Available WHERE Methods

```rust
.where_eq("col", value)         // col = value
.where_neq("col", value)        // col != value
.where_gt("col", value)         // col > value
.where_gte("col", value)        // col >= value
.where_lt("col", value)         // col < value
.where_lte("col", value)        // col <= value
.where_like("col", "%pattern%".to_string())   // col LIKE pattern
.where_ilike("col", "%pattern%".to_string())  // col ILIKE pattern (case-insensitive)
.where_null("col")              // col IS NULL
.where_not_null("col")          // col IS NOT NULL
.where_between("col", low, high) // col >= low AND col <= high
```

### OR Conditions

```rust
let users = ctx.set::<User>().query()
    .or(|q| q
        .where_eq("name", "Alice".to_string())
        .where_eq("name", "Bob".to_string())
    )
    .to_list()?;
// WHERE (name = $1 OR name = $2)
```

### Sorting

```rust
let users = ctx.set::<User>().query()
    .order_by("name")          // ASC
    .order_by_desc("id")       // DESC
    .to_list()?;
```

### Pagination

```rust
// Manual
let users = ctx.set::<User>().query()
    .limit(10)
    .offset(20)
    .to_list()?;

// Shorthand (1-based page number)
let page2 = ctx.set::<User>().query()
    .paginate(2, 10)   // page 2, 10 per page
    .to_list()?;
```

### Terminal Operations

```rust
.to_list()?        // Vec<T>        — all matching entities
.first()?          // Option<T>     — first match (or None)
.single()?         // T             — exactly one match (error if 0 or 2+)
.any()?            // bool          — true if any row matches
.count()?          // i64           — count of matching rows
```

### Aggregates

```rust
let total  = ctx.set::<Order>().query().sum("amount")?;   // Option<f64>
let avg    = ctx.set::<Order>().query().avg("amount")?;    // Option<f64>
let min    = ctx.set::<Order>().query().min("amount")?;    // Option<f64>
let max    = ctx.set::<Order>().query().max("amount")?;    // Option<f64>
```

### Combined Example

```rust
let recent_admins = ctx.set::<User>().query()
    .where_eq("role", "admin".to_string())
    .where_gte("age", 18)
    .where_not_null("email")
    .order_by_desc("created_at")
    .paginate(1, 25)
    .to_list()?;
```

---

## Unit of Work (Change Tracking)

Queue multiple changes and commit them in a **single transaction**.

### Queue Changes

```rust
// Queue inserts
ctx.add(&User { id: 0, name: "Alice".into(), email: "alice@example.com".into() });
ctx.add(&User { id: 0, name: "Bob".into(), email: "bob@example.com".into() });

// Queue updates
let mut user = ctx.set::<User>().find(1)?.unwrap();
user.name = "Updated".into();
ctx.update(&user);

// Queue deletes
ctx.remove::<User>(5);           // by primary key
ctx.remove_entity(&some_user);   // by entity reference
```

### Commit All

```rust
let affected_rows = ctx.save_changes()?;
println!("Applied {} changes", affected_rows);
```

### Inspect Pending Changes

```rust
if ctx.has_changes() {
    println!("Pending: {}", ctx.pending_count());

    let summary = ctx.change_summary();
    println!("  Added:    {}", summary.added);
    println!("  Modified: {}", summary.modified);
    println!("  Deleted:  {}", summary.deleted);
}
```

### Discard Changes

```rust
ctx.discard_changes(); // clears all pending changes without executing
```

---

## Relationships & Eager Loading

### One-to-Many (e.g., User → Posts)

```rust
// Via DbSet
let users_with_posts = ctx.set::<User>()
    .include_many::<Post>("user_id")
    .load()?;

for item in &users_with_posts {
    println!("User: {} has {} posts", item.entity.name, item.related.len());
}

// Via QueryBuilder (with filters)
let filtered = ctx.set::<User>().query()
    .where_eq("name", "Alice".to_string())
    .include_many::<Post>("user_id")?;
```

Returns `Vec<Related<User, Post>>` where:
```rust
struct Related<T, R> {
    pub entity: T,       // parent entity
    pub related: Vec<R>, // child entities
}
```

### Many-to-One (e.g., Post → User)

```rust
let posts_with_author = ctx.set::<Post>()
    .include_one::<User>("user_id")
    .load()?;

for item in &posts_with_author {
    println!("Post: {} by {:?}", item.entity.title, item.related.as_ref().map(|u| &u.name));
}
```

Returns `Vec<WithOne<Post, User>>` where:
```rust
struct WithOne<T, R> {
    pub entity: T,            // parent entity
    pub related: Option<R>,   // related entity (None if FK is NULL)
}
```

---

## Migrations & Schema Management

### Auto-Migrate

Compares desired schema to actual database and applies all changes:

```rust
let result = ctx.migrate(&[
    User::table_def(),
    Post::table_def(),
])?;
println!("{}", result); // summary of applied operations
```

### Preview SQL (Dry Run)

```rust
let result = ctx.migration_sql(&[
    User::table_def(),
    Post::table_def(),
])?;

for op in &result.operations {
    println!("-- {}", op.to_sql());
}
```

### Ensure Tables Exist

Creates missing tables without modifying existing ones:

```rust
ctx.ensure_created(&[
    User::table_def(),
    Post::table_def(),
])?;
```

### Drop Tables

```rust
ctx.ensure_deleted(&["posts", "users"])?;
```

### Named Migrations

```rust
use rustorm::prelude::MigrationOp;

ctx.apply_migration("001_add_status_column", &[
    MigrationOp::RawSql("ALTER TABLE users ADD COLUMN status TEXT DEFAULT 'active'".into()),
])?;

// Check applied migrations
let applied = ctx.applied_migrations()?;
for name in &applied {
    println!("Applied: {}", name);
}
```

### Migration Operations

| Operation | Description |
|---|---|
| `MigrationOp::CreateTable(TableDef)` | CREATE TABLE from definition |
| `MigrationOp::DropTable(name)` | DROP TABLE CASCADE |
| `MigrationOp::AddColumn(table, ColumnDef)` | ALTER TABLE ADD COLUMN |
| `MigrationOp::DropColumn(table, column)` | ALTER TABLE DROP COLUMN |
| `MigrationOp::AlterColumnType(table, column, new_type)` | ALTER COLUMN TYPE |
| `MigrationOp::AddForeignKey(table, ForeignKeyConstraint)` | ADD CONSTRAINT FOREIGN KEY |
| `MigrationOp::DropForeignKey(table, constraint_name)` | DROP CONSTRAINT |
| `MigrationOp::RawSql(sql)` | Execute arbitrary SQL |

---

## Soft Delete

Mark entities as deleted without physically removing them from the database.

### Enable Soft Delete

```rust
#[derive(Entity, Clone, Debug)]
#[table("articles")]
#[soft_delete]                   // uses "is_deleted" column by default
struct Article {
    #[primary_key]
    #[auto_increment]
    id: i32,
    title: String,
    is_deleted: bool,            // must exist in the struct
}

// Or with a custom column name:
#[soft_delete("deleted")]
```

### Behavior

```rust
// remove() sets is_deleted = true (instead of DELETE)
ctx.set::<Article>().remove(1)?;

// all() and find() automatically exclude soft-deleted rows
let articles = ctx.set::<Article>().all()?;  // only non-deleted

// Include soft-deleted rows
let all_articles = ctx.set::<Article>().with_deleted().to_list()?;

// Restore a soft-deleted entity
ctx.set::<Article>().restore(1)?;

// Permanently delete (bypass soft delete)
ctx.set::<Article>().force_remove(1)?;
```

---

## Optimistic Concurrency

Prevent lost updates when multiple processes modify the same row.

### Enable Row Versioning

```rust
#[derive(Entity, Clone, Debug)]
#[table("products")]
struct Product {
    #[primary_key]
    #[auto_increment]
    id: i32,
    name: String,
    price: f64,
    #[row_version]              // enables optimistic concurrency
    version: i32,
}
```

### How It Works

When updating, the ORM automatically:
1. Adds `WHERE version = <current_value>` to the UPDATE statement
2. Adds `SET version = version + 1` to auto-increment the version
3. Returns `OrmError::Concurrency` if the row was modified by another process (0 rows affected)

```rust
let mut product = ctx.set::<Product>().find(1)?.unwrap();
product.price = 29.99;

match ctx.set::<Product>().update(&product) {
    Ok(_) => println!("Updated successfully"),
    Err(OrmError::Concurrency(msg)) => println!("Conflict: {}", msg),
    Err(e) => return Err(e),
}
```

---

## Global Query Filters

Automatically apply WHERE conditions to all queries for an entity type. Useful for multi-tenancy, row-level security, or custom filtering.

### Add Filters

```rust
// All Post queries will include: WHERE tenant_id = 1
ctx.add_global_filter::<Post>("tenant_id = 1");

// Multiple filters are ANDed together
ctx.add_global_filter::<Post>("status = 'published'");

// Now all Post queries automatically include both conditions:
let posts = ctx.set::<Post>().all()?;
// SELECT ... FROM posts WHERE tenant_id = 1 AND status = 'published'
```

### Remove Filters

```rust
ctx.clear_global_filters::<Post>();    // clear filters for Post only
ctx.clear_all_global_filters();        // clear filters for all entities
```

---

## Query Interceptors & Logging

Intercept every SQL query for logging, auditing, metrics, or caching.

### Built-in Loggers

```rust
use std::sync::Arc;
use std::time::Duration;

// Log all SQL to stderr
ctx.add_interceptor(Arc::new(PrintLogger));

// Log only slow queries
ctx.add_interceptor(Arc::new(SlowQueryLogger {
    threshold: Duration::from_millis(100),
}));
```

### Custom Interceptor

```rust
use rustorm::prelude::{QueryInterceptor, QueryEvent};

struct AuditInterceptor;

impl QueryInterceptor for AuditInterceptor {
    fn before_query(&self, event: &QueryEvent) -> bool {
        println!("[AUDIT] SQL: {} (params: {})", event.sql, event.param_count);
        true // return false to suppress execution
    }

    fn after_query(&self, event: &QueryEvent) {
        if let Some(duration) = event.duration {
            println!("[AUDIT] Completed in {:.2}ms", duration.as_secs_f64() * 1000.0);
        }
    }

    fn on_error(&self, sql: &str, error: &str) {
        eprintln!("[AUDIT ERROR] {} — Query: {}", error, sql);
    }
}

ctx.add_interceptor(Arc::new(AuditInterceptor));
```

### QueryEvent Fields

| Field | Type | Description |
|---|---|---|
| `sql` | `&str` | The SQL statement |
| `param_count` | `usize` | Number of parameters |
| `duration` | `Option<Duration>` | Execution time (set in `after_query`) |
| `rows_affected` | `Option<u64>` | Row count (set in `after_query`) |

### Remove Interceptors

```rust
ctx.clear_interceptors();
```

---

## Connection Pool

Thread-safe connection pooling with auto-return.

### Create a Pool

```rust
let config = DbConfig::new("localhost", 5432, "mydb", "postgres", "secret");
let pool = ConnectionPool::new(config, 10)?; // max 10 connections
```

### Borrow a Connection

```rust
{
    let mut conn = pool.get()?; // blocks if pool is exhausted
    conn.client().query("SELECT 1", &[])?;
} // connection auto-returns to pool on drop
```

### Use with DbContext

```rust
let client = pool.take()?; // takes ownership (not returned to pool)
let mut ctx = DbContext::from_client(client)?;

ctx.set::<User>().add(&user)?;
```

### Pool Stats

```rust
println!("Idle:  {}", pool.idle_count());   // connections waiting in pool
println!("Total: {}", pool.total_count());  // total connections created
println!("Max:   {}", pool.max_size());     // max pool capacity
```

---

## Explicit Transactions

Execute multiple operations in a single transaction with automatic rollback on error.

```rust
ctx.transaction(|tx| {
    tx.execute("INSERT INTO users (name, email) VALUES ($1, $2)",
        &[&"Alice", &"alice@example.com"])?;
    tx.execute("INSERT INTO users (name, email) VALUES ($1, $2)",
        &[&"Bob", &"bob@example.com"])?;
    Ok(())
})?;
// Committed on Ok, rolled back on Err
```

> **Note:** `save_changes()` (Unit of Work) also runs in a transaction internally.

---

## Database Seeding

Seed initial data using a reusable seeder.

### Define a Seeder

```rust
struct AppSeeder;

impl DbSeeder for AppSeeder {
    fn seed(ctx: &mut DbContext) -> OrmResult<()> {
        ctx.set::<User>().add(&User {
            id: 0,
            name: "Admin".into(),
            email: "admin@example.com".into(),
        })?;
        ctx.set::<User>().add(&User {
            id: 0,
            name: "System".into(),
            email: "system@example.com".into(),
        })?;
        Ok(())
    }
}
```

### Run the Seeder

```rust
ctx.seed::<AppSeeder>()?;
```

---

## Raw SQL

### Query (returns entities)

```rust
let users: Vec<User> = ctx.raw_query(
    "SELECT id, name, email FROM users WHERE name ILIKE $1",
    &[&"%alice%"],
)?;
```

### Execute (returns affected rows)

```rust
let affected = ctx.raw_execute(
    "UPDATE users SET email = $1 WHERE id = $2",
    &[&"new@example.com", &1i32],
)?;
```

### Access the Underlying Client

```rust
let client = ctx.client();
let rows = client.query("SELECT version()", &[])?;
```

---

## Error Handling

All operations return `OrmResult<T>` (alias for `Result<T, OrmError>`).

### OrmError Variants

| Variant | Description |
|---|---|
| `OrmError::Postgres(e)` | Underlying PostgreSQL driver error |
| `OrmError::Config(msg)` | Configuration / connection string error |
| `OrmError::NotFound(msg)` | Entity not found (e.g., `single()` on empty result) |
| `OrmError::Validation(msg)` | Validation failure (e.g., `single()` returns 2+ rows) |
| `OrmError::Migration(msg)` | Migration error |
| `OrmError::Concurrency(msg)` | Optimistic concurrency conflict |
| `OrmError::Unknown(msg)` | Catch-all for unexpected errors |

### Pattern Matching

```rust
match ctx.set::<User>().find(99) {
    Ok(Some(user)) => println!("Found: {}", user.name),
    Ok(None)       => println!("Not found"),
    Err(OrmError::Postgres(e)) => eprintln!("DB error: {}", e),
    Err(e)         => eprintln!("Error: {}", e),
}
```

---

## Full Example

```rust
use rustorm::prelude::*;
use std::sync::Arc;
use std::time::Duration;

// ─── Define Entities ─────────────────────────────

#[derive(Entity, Clone, Debug)]
#[table("users")]
struct User {
    #[primary_key]
    #[auto_increment]
    id: i32,
    name: String,
    email: String,
}

#[derive(Entity, Clone, Debug)]
#[table("posts")]
struct Post {
    #[primary_key]
    #[auto_increment]
    id: i32,
    title: String,
    body: String,
    #[foreign_key("users", "id")]
    user_id: i32,
}

// ─── Seeder ──────────────────────────────────────

struct AppSeeder;
impl DbSeeder for AppSeeder {
    fn seed(ctx: &mut DbContext) -> OrmResult<()> {
        ctx.set::<User>().add(&User { id: 0, name: "Admin".into(), email: "admin@app.com".into() })?;
        Ok(())
    }
}

fn main() -> OrmResult<()> {
    // Connect
    let mut ctx = DbContext::connect(
        "Server=localhost;Port=5432;Database=mydb;Username=postgres;Password=secret"
    )?;

    // Add interceptors
    ctx.add_interceptor(Arc::new(PrintLogger));
    ctx.add_interceptor(Arc::new(SlowQueryLogger { threshold: Duration::from_millis(50) }));

    // Migrate
    ctx.migrate(&[User::table_def(), Post::table_def()])?;

    // Seed
    ctx.seed::<AppSeeder>()?;

    // Immediate CRUD
    let user = User { id: 0, name: "Alice".into(), email: "alice@app.com".into() };
    ctx.set::<User>().add(&user)?;

    let all_users = ctx.set::<User>().all()?;
    println!("Users: {:?}", all_users);

    // Query Builder
    let filtered = ctx.set::<User>().query()
        .where_like("name", "%Ali%".to_string())
        .order_by("name")
        .limit(10)
        .to_list()?;
    println!("Filtered: {:?}", filtered);

    // Eager Loading
    let users_with_posts = ctx.set::<User>().query()
        .where_gt("id", 0)
        .include_many::<Post>("user_id")?;

    for item in &users_with_posts {
        println!("{} has {} posts", item.entity.name, item.related.len());
    }

    // Unit of Work
    ctx.add(&User { id: 0, name: "Bob".into(), email: "bob@app.com".into() });
    ctx.add(&User { id: 0, name: "Carol".into(), email: "carol@app.com".into() });
    let rows = ctx.save_changes()?;
    println!("Saved {} changes", rows);

    // Transaction
    ctx.transaction(|tx| {
        tx.execute("INSERT INTO users (name, email) VALUES ($1, $2)", &[&"Dave", &"dave@app.com"])?;
        Ok(())
    })?;

    // Global Filter
    ctx.add_global_filter::<Post>("user_id = 1");
    let posts = ctx.set::<Post>().all()?; // auto-filtered
    println!("Posts for user 1: {:?}", posts);

    Ok(())
}
```

---

## Architecture Overview

```
rustorm (lib crate)
├── entity.rs          — Entity trait (core mapping)
├── dbset.rs           — DbSet<T> (immediate CRUD)
├── context.rs         — DbContext (central orchestrator)
├── config.rs          — DbConfig (connection parsing)
├── error.rs           — OrmError / OrmResult
├── interceptor.rs     — QueryInterceptor, PrintLogger, SlowQueryLogger
├── pool.rs            — ConnectionPool, PooledConnection
├── seed.rs            — DbSeeder trait
├── query/
│   ├── builder.rs     — QueryBuilder (LINQ-style)
│   └── filter.rs      — WhereClause, WhereGroup
├── tracking/
│   ├── tracker.rs     — ChangeTracker (Unit of Work)
│   └── state.rs       — EntityState enum
├── relation/
│   ├── types.rs       — Related<T,R>, WithOne<T,R>, ForeignKeyDef
│   └── include.rs     — IncludeMany, IncludeOne (eager loading)
└── migration/
    ├── schema.rs      — TableDef, ColumnDef, ForeignKeyConstraint
    ├── diff.rs        — Schema diffing
    ├── operations.rs  — MigrationOp enum
    └── migrator.rs    — Migrator (apply, preview, history)

rustorm-macros (proc-macro crate)
└── lib.rs             — #[derive(Entity)] macro
```

## License

MIT
