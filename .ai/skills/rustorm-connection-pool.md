# rustorm-connection-pool

- Capacity belongs to a `Slot`. No path may release it by hand and by drop.
- Never hold a mutex across an await or while closing a connection.
- Reset before reuse; on any failure, or if a query is unfinished, discard.
- Statistics must satisfy `total == idle + in_use + connecting <= max`.
- Run `pool_sync` and `pool_async` several times: the failures are races.
