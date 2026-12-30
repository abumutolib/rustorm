# Rustorm

An Entity Framework-style ORM for PostgreSQL: derive an entity, query it with a
fluent or typed builder, collect changes in a unit of work, and migrate the schema.
The same API exists twice — blocking, and natively async on Tokio.

- [Install](#install) · [Entities](#entities) · [Connect](#connect) · [CRUD](#crud)
  · [Queries](#queries) · [Unit of work](#unit-of-work) · [Transactions](#transactions)
- [Pools](#connection-pools) · [TLS](#tls) · [Relationships](#relationships)
  · [Migrations](#migrations) · [Concurrency](#optimistic-concurrency)
  · [Filters](#soft-delete-and-global-filters) · [Logging](#logging)
- [Errors](#errors) · [Raw SQL](#raw-sql) · [Limitations](#limitations) · [More](#more-documentation)

Every Rust block below is compiled as a test. Complete programs are in
[rustorm/examples](rustorm/examples), and a small web service is in
[examples/axum-app](examples/axum-app).

## Install

```toml
[dependencies]
# A service: native async, `time`, verified TLS. No blocking driver and no chrono.
rustorm = { git = "https://github.com/abumutolib/rustorm", tag = "v0.3.0", default-features = false, features = ["async", "time", "tls-rustls", "tracing"] }
```

Stable versions are the `v*` tags on the
[releases page](https://github.com/abumutolib/rustorm/releases). Rustorm is not on crates.io. The package named `rustorm` there is a different project.

| Feature | Default | Adds |
|---|---|---|
| `sync` | yes | blocking API on the `postgres` crate |
| `async` | | native async API on `tokio-postgres` |
| `time` | yes | date and time types of the `time` crate |
| `chrono` | | the same for `chrono`, for existing code; that crate is unmaintained |
| `tls-rustls` | | verified TLS for the enabled providers |
| `tracing` | | structured events; no subscriber is installed |
| `json` | | `serde_json::Value` as `JSONB` |
| `decimal` | | `rust_decimal::Decimal` as `NUMERIC` |

At least one provider is required. For async only, set `default-features = false`.
Requires Rust 1.85. Tested with PostgreSQL 16, 17 and 18 on Linux, and 16 on Windows.

## Entities

```rust
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[table("app.articles")]
#[soft_delete]
struct Article {
    #[auto_increment]
    id: i64,
    #[column("headline")]
    title: String,
    #[foreign_key("app.users", "id")]
    author_id: Option<i32>,
    #[sql_type("VARCHAR(40)")]
    #[generated]
    slug: Option<String>,
    #[row_version]
    version: i32,
    is_deleted: bool,
    #[not_mapped]
    cached: bool,
}
```

| Attribute | On | Meaning |
|---|---|---|
| `#[table("name")]` | struct | table, optionally `schema.name`; default: snake case plus `s` |
| `#[soft_delete]`, `#[soft_delete("col")]` | struct | removing sets a flag instead of deleting |
| `#[rustorm(crate = "path")]` | struct | path of a renamed `rustorm` dependency |
| `#[primary_key]` | field | default: the field named `id` |
| `#[auto_increment]` | field | `SERIAL`; not sent on insert |
| `#[generated]` | field | the database fills it; not sent on insert |
| `#[column("name")]` | field | column name |
| `#[sql_type("TYPE")]` | field | column type in generated schemas |
| `#[sql_default("expr")]` | field | column default in generated schemas, such as `now()` |
| `#[foreign_key("table", "column")]` | field | relationship |
| `#[row_version]` | field | optimistic concurrency; `i16`, `i32` or `i64` |
| `#[not_mapped]` | field | not a column; filled with `Default` when read |

Mistakes such as a missing key, a duplicate column, an invalid name or an
unsupported type are compile errors that point at the field.

| Rust | PostgreSQL | Rust | PostgreSQL |
|---|---|---|---|
| `i16` / `i32` / `i64` | `SMALLINT` / `INTEGER` / `BIGINT` | `Uuid` | `UUID` |
| `f32` / `f64` | `REAL` / `DOUBLE PRECISION` | `OffsetDateTime` | `TIMESTAMPTZ` |
| `bool` | `BOOLEAN` | `PrimitiveDateTime` | `TIMESTAMP` |
| `String` | `TEXT` | `Date` / `Time` | `DATE` / `TIME` |
| `Vec<u8>` | `BYTEA` | `Vec<T>` | array of `T` |

The date types are those of `time`. With the feature `chrono`, `DateTime<Utc>`, `NaiveDateTime`,
`NaiveDate` and `NaiveTime` map to the same columns. PostgreSQL stores an instant with
microseconds: an `OffsetDateTime` comes back in UTC, without its original offset and without
nanoseconds. `infinity` is a decoding error.

`Option<T>` is the nullable form. Implement `rustorm::types::TypeMapping` for your own types.

**Names.** `users`, `Users` and `USERS` all mean the table `users`, as in SQL. To
keep the case of a name, quote it: `#[table("\"Users\"")]`. Everything is quoted in
the generated SQL, so reserved words work.

## Connect

```rust,no_run
use rustorm::prelude::*;

fn blocking() -> OrmResult<()> {
    let url = std::env::var("APP_DATABASE").expect("APP_DATABASE");
    // Host=db.internal;Port=5432;Database=app;Username=app;Password="p;w'd";SslMode=VerifyFull
    let mut db = DbContext::connect(&url)?;
    db.raw_execute("SELECT 1", &[])?;
    Ok(())
}

async fn native() -> OrmResult<()> {
    let config = DbConfig::new("localhost", 5432, "app", "app", "secret");
    let mut db = AsyncDbContext::connect_with(&config).await?;
    db.raw_execute("SELECT 1", &[]).await?;
    Ok(())
}
```

The connection string accepts `Host`/`Server`, `Port`, `Database`/`Db`,
`Username`/`User`/`Uid`, `Password`/`Pwd`, `SslMode`, `RootCertificate` and
`Timeout`. Quote values that contain `;`. Other keys are ignored, except
unsupported TLS keys, which are errors. The password is
never part of `Debug`, `Display`, errors or log events.

## CRUD

The async version of every method below is the same call followed by `.await`.

```rust,no_run
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
struct User {
    #[auto_increment]
    id: i32,
    name: String,
}

fn crud(db: &mut DbContext) -> OrmResult<()> {
    let ann = User { id: 0, name: "Ann".into() };
    let mut ann = db.set::<User>().add_returning(&ann)?; // now has its id
    db.set::<User>().add_range(&[ann.clone(), ann.clone()])?; // one transaction

    ann.name = "Anna".into();
    db.set::<User>().update(&ann)?;
    let found: Option<User> = db.set::<User>().find(ann.id)?;
    let everyone: Vec<User> = db.set::<User>().all()?;
    println!("{found:?} of {}", everyone.len());

    db.set::<User>().remove(ann.id)?;
    db.set::<User>().remove_range(&[1, 2, 3])?;
    Ok(())
}
```

## Queries

```rust,no_run
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
struct User {
    #[auto_increment]
    id: i32,
    name: String,
    age: Option<i32>,
}

fn queries(db: &mut DbContext) -> OrmResult<()> {
    // Typed: a wrong column or value type does not compile.
    let adults = db
        .set::<User>()
        .query()
        .filter(User::AGE.ge(18).and(User::NAME.like("A%").or(User::NAME.eq("Bob"))))
        .order_by(User::NAME.asc())
        .paginate(1, 20)
        .to_list()?;

    // By name, for example when the column is chosen at run time.
    let ids = db
        .set::<User>()
        .query()
        .where_in("name", vec!["Ann", "Bob"])
        .or(|q| q.where_null("age").where_gt("age", 65))
        .pluck::<i32>("id")?;

    // An error unless exactly one row matches.
    let one: User = db.set::<User>().query().where_eq("id", 1).single()?;

    // Set-based writes need a condition.
    db.set::<User>().query().where_eq("id", one.id).update(|set| set.set("age", 30))?;
    db.set::<User>().query().where_lt("age", 0).delete()?;
    println!("{} {}", adults.len(), ids.len());
    Ok(())
}
```

- Filters: `where_eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `like`, `ilike`, `between`, `in`,
  `not_in`, `null`, `not_null`, `raw`. Successive filters are joined with AND; those inside
  `or(..)` with OR.
- Results: `to_list`, `first`, `single`, `single_or_default`, `any`, `count`, `sum`, `sum_as`,
  `avg`, `min`, `max`, `pluck`.
- Values are always bound as parameters. Column names are validated and quoted;
  SQL expressions are accepted only by `where_raw`. For user input in `LIKE`, use
  `rustorm::sql::escape_like`.

## Unit of work

```rust,no_run
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
struct Task {
    id: i32,
    title: String,
}

fn unit_of_work(db: &mut DbContext) -> OrmResult<()> {
    db.add(&Task { id: 1, title: "write".into() });
    db.update(&Task { id: 1, title: "rewrite".into() });
    db.remove::<Task, _>(2);
    println!("{}", db.change_summary());
    db.save_changes()?; // in the order they were queued, all or nothing
    Ok(())
}
```

After an error nothing was stored and the queue is unchanged, so `save_changes` can be
repeated. The exception is `UnknownCommitOutcome` (see [Errors](#errors)): the context
then refuses to save until you call `discard_changes()`.

## Transactions

```rust,no_run
use rustorm::prelude::*;
use std::time::Duration;

#[derive(Debug, Clone, Entity)]
struct Account {
    id: i32,
    balance: i64,
}

async fn withdraw(db: &mut AsyncDbContext, id: i32, amount: i64) -> OrmResult<bool> {
    let options = TransactionOptions::new()
        .isolation(IsolationLevel::ReadCommitted)
        .lock_timeout(Duration::from_secs(2))
        .statement_timeout(Duration::from_secs(5));
    let mut tx = db.begin_transaction_with(&options).await?;
    let mut account =
        tx.set::<Account>().query().where_eq("id", id).for_update().single().await?;
    if account.balance < amount {
        return Ok(false); // dropping the transaction rolls it back
    }
    account.balance -= amount;
    tx.set::<Account>().update(&account).await?;
    tx.commit().await?;
    Ok(true)
}

async fn withdraw_with_retry(db: &mut AsyncDbContext) -> OrmResult<bool> {
    let mut attempts = RetryPolicy::new(3).attempts();
    loop {
        match withdraw(db, 1, 10).await {
            // Repeats serialization failures and deadlocks; returns everything else.
            Err(error) => attempts.retry(error).await?,
            done => return done,
        }
    }
}
```

- `savepoint()` nests; a failure inside it does not spoil the outer transaction.
- Locks: `for_update`, `for_no_key_update`, `for_share`, `for_key_share`, each with
  `nowait()` or `skip_locked()`.
- Committing after an ignored statement error returns `TransactionAborted`. PostgreSQL
  itself would answer such a `COMMIT` with a silent rollback.
- The blocking provider offers `with_retry(&options, &policy, |tx| ..)` and
  `transaction(|tx| ..)`.

## Connection pools

```rust,no_run
use rustorm::prelude::*;
use std::time::Duration;

async fn pooled() -> OrmResult<()> {
    let pool = AsyncConnectionPool::builder()
        .min_connections(2)
        .max_connections(16)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(3))
        .idle_timeout(Duration::from_secs(600))
        .max_lifetime(Duration::from_secs(1800))
        .build(DbConfig::new("localhost", 5432, "app", "app", "secret"))
        .await?;
    let mut db = pool.acquire().await?; // an AsyncDbContext
    db.raw_execute("SELECT 1", &[]).await?;
    drop(db);
    println!("{:?}", pool.stats());
    pool.close(Duration::from_secs(10)).await;
    Ok(())
}
```

`ConnectionPool` has the same settings; `context()` borrows a `DbContext` and `get()`
the driver's client. Both pools check a connection before handing it out. When it comes
back they roll back open transactions and reset roles, settings, temporary tables,
advisory locks and `LISTEN`. A connection whose query was cancelled is replaced.

**Prepared statements** are cached per connection, 128 by default, which roughly halves the
time of short statements ([measurements](docs/benchmarks/0.3.0/README.md)). The cache survives the
return to the pool and repairs itself after `DISCARD ALL` or a schema change.
`DbConfig::statement_cache(n)` sets the size and 0 turns it off;
`pool.stats().statement_cache` counts hits, misses and evictions.

**Timeouts** are settings of `DbConfig`:

| Setting | Default | Limits |
|---|---|---|
| `connect_timeout` | 10 s | the whole connection attempt |
| `network_timeout` | 60 s | a peer that vanished (TCP keepalive); not a slow query |
| `statement_timeout`, `lock_timeout` | none | enforced by the server, for each statement |

`tokio::time::timeout` around an async call is safe: the pool cancels the query and replaces the
connection. During a commit it leaves an unknown outcome, like a lost connection.

## TLS

```rust,no_run
use rustorm::prelude::*;

fn tls() -> OrmResult<DbConfig> {
    let tls = TlsConfig::with_ca_file("/etc/ssl/db-ca.pem")?; // or TlsConfig::system_roots()
    Ok(DbConfig::new("db.internal", 5432, "app", "app", "secret").tls(TlsMode::Require(tls)))
}
```

There are two modes: disabled (the default) and required. Required always verifies the
certificate chain, the host name and the expiry date, and never falls back to plain
text. Use `client_identity` for client certificates. In a connection string, write
`SslMode=VerifyFull` and optionally `RootCertificate=/path/ca.pem`.

## Relationships

```rust,no_run
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
struct User {
    id: i32,
    name: String,
}

#[derive(Debug, Clone, Entity)]
struct Post {
    id: i32,
    #[foreign_key("users", "id")]
    author_id: i32,
}

fn relationships(db: &mut DbContext) -> OrmResult<()> {
    for user in db.set::<User>().query().where_like("name", "A%").include_many::<Post>("author_id")? {
        println!("{} has {} posts", user.entity.name, user.related.len());
    }
    for post in db.set::<Post>().include_one::<User>("author_id").all()? {
        println!("{:?} by {:?}", post.entity, post.related);
    }
    Ok(())
}
```

Each call runs two statements, however many rows there are. Keys can have any supported
hashable type.

## Migrations

```rust,no_run
use rustorm::prelude::*;

fn migrate(db: &mut DbContext) -> OrmResult<()> {
    let sql = |text: &str| vec![MigrationOp::RawSql(text.into())];
    let migrations = [
        Migration::new(1, "create users", sql("CREATE TABLE users (id int PRIMARY KEY, name text)"))
            .down(sql("DROP TABLE users"))
            .allow_raw_sql(), // "I have read it": raw SQL is not inspected
        Migration::new(
            2,
            "index users",
            vec![
                // A failed build leaves an invalid index behind.
                MigrationOp::RawSql("DROP INDEX CONCURRENTLY IF EXISTS users_name".into()),
                MigrationOp::RawSql("CREATE INDEX CONCURRENTLY users_name ON users (name)".into()),
            ],
        )
        .non_transactional()
        .allow_raw_sql(),
    ];
    for planned in db.migrator().dry_run(&migrations)? {
        println!("{planned:?}");
    }
    for status in db.migrator().status(&migrations)? {
        println!("{status:?}");
    }
    let applied = db.migrator().run(&migrations)?;
    println!("applied {applied:?}");
    Ok(())
}
```

- Applied migrations are recorded with a checksum. An edited, reordered or unconfirmed
  migration stops the run before anything is executed. Destructive operations are confirmed with
  `allow_destructive()`, raw SQL with `allow_raw_sql()`.
- `dry_run` lists the pending operations with their SQL and risk, and executes nothing.
- Concurrent runners wait for each other and apply each migration once.
- For development, `db.migrate(&[User::table_def()])` creates and extends tables from the
  entities, and corrects nullability, declared defaults and primary keys. It refuses to drop or
  convert a column; `migration_sql` shows the plan and
  `migrator().auto_migrate_destructive(..)` carries it out. `ensure_created` creates missing
  tables only.

Rustorm never migrates by itself. Run migrations as a deployment step.

## Optimistic concurrency

With `#[row_version]`, `update`, `remove_entity` and `save_changes` compare the version
they read with the stored one. A stale write changes nothing and returns
`OrmError::Concurrency`. `update_returning` hands back the new version.

## Soft delete and global filters

```rust,no_run
use rustorm::prelude::*;

#[derive(Debug, Clone, Entity)]
#[soft_delete]
struct Note {
    id: i32,
    tenant: i32,
    is_deleted: bool,
}

fn filters(db: &mut DbContext) -> OrmResult<()> {
    db.set::<Note>().remove(1)?; // sets is_deleted
    let with_deleted = db.set::<Note>().with_deleted().to_list()?;
    db.set::<Note>().restore(1)?;
    db.set::<Note>().force_remove(1)?;

    db.add_global_filter::<Note>("tenant = 7"); // raw SQL: never build it from user input
    println!("{} {}", with_deleted.len(), db.set::<Note>().count()?);
    Ok(())
}
```

Global filters apply to reads, included relations, updates and deletes, but not to
inserts or raw SQL. They are a convenience, not a security boundary: use PostgreSQL's
row-level security to isolate tenants.

## Logging

`TracingInterceptor` (feature `tracing`) emits the operation, table, duration and row
count of each statement, never SQL text or values. `PrintLogger` and `SlowQueryLogger`
print redacted SQL. Implement `QueryInterceptor` for your own, and pass it to
`add_interceptor` or to the pool builder.

## Errors

```rust
use rustorm::prelude::*;

fn answer(error: &OrmError) -> &'static str {
    match error.kind() {
        ErrorKind::UniqueViolation => "already exists",
        ErrorKind::UnknownCommitOutcome => "check whether it was stored before repeating it",
        _ if error.is_retryable_transaction() => "run the whole transaction again",
        _ if error.is_transient() => "try again later",
        _ => "failed",
    }
}
```

`Display` and `Debug` leave out PostgreSQL's message and detail, because those contain row
values. The original is available from `db_error()` and `source()`. Reporters that print
the whole source chain, such as `anyhow` with `{:?}`, will print it.

**Unknown commit outcome.** If the connection fails during `COMMIT`, nobody can tell
whether the data was stored. Rustorm reports this separately and never retries it. Store
an operation id in the same transaction and look it up before repeating, as
[replacement.rs](rustorm/tests/replacement.rs) does.

## Raw SQL

```rust,no_run
use rustorm::prelude::*;

#[derive(Debug, Entity)]
struct Total {
    id: i32,
    total: i64,
}

fn raw(db: &mut DbContext) -> OrmResult<()> {
    let sql = "SELECT user_id AS id, count(*) AS total FROM posts WHERE user_id > $1 GROUP BY 1";
    let totals = db.raw_query::<Total>(sql, &[&10])?;
    db.raw_execute("DELETE FROM posts WHERE user_id = $1", &[&10])?;
    println!("{totals:?}");
    Ok(())
}
```

`db.client()` returns the driver's client; on the async provider, use `db.client().raw()`.

## Limitations

- Proxies that pool transactions, such as PgBouncer in that mode, are not supported. Session
  pooling works.
- No composite primary keys, many-to-many helper, identity map or automatic change detection.
- The schema comparison ignores indexes, `UNIQUE` and `CHECK` constraints, constraints over several
  columns, and defaults that only the database has. Use versioned migrations for these.
- A blocking pool opens `min_connections` once, in `build`; it has no background thread.
- On an async context that did not come from a pool, a dropped query keeps running on the
  server, and the next call waits for it.
- A blocking call has no strict overall time limit. `statement_timeout` limits the server's work,
  `network_timeout` detects a vanished peer. `db.client().cancel_token()` cancels a running query from
  another thread, but over TLS you have to supply the driver's connector yourself.

## More documentation

[Architecture](docs/architecture/README.md) · [Decisions](docs/decisions) ·
[Upgrading from 0.2](docs/migration-guides/0.2-to-0.3.md) · [Testing](docs/testing/README.md) ·
[Benchmarks](docs/benchmarks/README.md) · [Changelog](CHANGELOG.md) ·
[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## License

MIT
