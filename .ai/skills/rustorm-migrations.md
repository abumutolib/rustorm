# rustorm-migrations

- Wait for the advisory lock by polling outside a transaction. Any open snapshot deadlocks with
  `CREATE INDEX CONCURRENTLY` in the runner that holds it.
- A new operation needs SQL, a description, and a risk class. When in doubt, choose the higher risk.
- Automatic comparison must never lose data without `auto_migrate_destructive`.
- After `migrate()`, a second call must find nothing to do, for every supported type.
- Keep reading history tables written by 0.2.
- Raw SQL needs `allow_raw_sql()`, never a parser that guesses what it does.
- A difference that cannot be resolved is reported as `Unsupported`, never passed over.
