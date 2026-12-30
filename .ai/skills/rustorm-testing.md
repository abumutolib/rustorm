# rustorm-testing

Read docs/testing/README.md.

- Each test owns its database (`common::TestDb`). Never use a database that a person works with.
- Poll with `eventually` instead of sleeping. Timeouts in assertions must survive a busy machine.
- `pg_locks` and `pg_stat_activity` cover the whole server: filter by database or process.
- Helpers block, so async tests that use them must be multi-threaded.
- Do not run all database suites at once; creating databases becomes the bottleneck.
