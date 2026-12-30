# Architecture

```text
rustorm-macros        #[derive(Entity)]: metadata, typed columns, row mapping
rustorm
  entity, types       what a mapped struct is
  query, sql          statement building; the only place that quotes identifiers
  dbset, relation     operations on one entity type
  tracking            queue of changes for save_changes
  transaction         BEGIN/SAVEPOINT/COMMIT, options, retry policy
  migration           schema reading, comparison, versioned runner
  interceptor         every statement passes through here
  context             ties the above to one connection
  statements          prepared statement cache of one connection
  driver              the only place that knows two providers exist
  pool/{sync,asynchronous}, config, tls
```

**One core, two providers.** All logic is written once as `async` code over the sealed trait
`driver::Driver`. The blocking implementation returns futures that are always ready, so its
public methods poll them once and return; no runtime or `block_on` is involved. The macro
`for_each_provider!` generates the public methods of both. See
[ADR-001](../decisions/ADR-001-provider-architecture.md).

**Path of a statement.** `DbSet` or `QueryBuilder` → SQL with placeholders plus boxed values →
interceptors → statement cache → `Driver` → decoding with `Entity::try_from_row`. The migrator and
transaction control bypass the cache. See [ADR-012](../decisions/ADR-012-statement-cache.md).

**Ownership.** A context owns a `Lease`: a client plus, if it is pooled, the reserved capacity.
Dropping it gives both back. A transaction borrows the context mutably, so the compiler prevents
other use of the connection.

**Invariants**

1. Capacity is released exactly once, by a drop guard, on every path.
2. A connection reaches another borrower only after `RESET_SQL` has succeeded.
3. A connection with an unfinished query is never reused.
4. A commit whose result is unknown is never reported as success or failure, or retried.
5. Values are bound; identifiers are validated and quoted; raw SQL enters through
   explicitly named functions only.
6. A statement is repeated automatically only when PostgreSQL's error proves that it did not run,
   and never inside a transaction.
7. Neither `Debug`, `Display` nor events contain passwords, values or server messages.
