# ADR-013: What each timeout covers

Status: accepted, 2026-12-29

## Context

"Timeout" can mean several things, and the two drivers do not offer the same guarantees.

## Decision

| Setting | Default | Covers |
|---|---|---|
| `connect_timeout` | 10 s | the whole attempt: name lookup, TCP, TLS, login. On both providers |
| `acquire_timeout` | 30 s | waiting for a pooled connection |
| `network_timeout` | 60 s | a peer that stopped answering, through TCP keepalive and, on Linux, `TCP_USER_TIMEOUT` |
| `statement_timeout`, `lock_timeout` | none | enforced by the server; sent at login, so they survive a pool reset |

`network_timeout` is not a limit for a query: a server that is busy but alive may take as long as it likes.

The blocking driver cannot abandon a connection attempt. It therefore runs in a thread of its own, which the caller stops waiting for. At most 32 abandoned attempts exist per pool; beyond that, `ConnectTimeout` is returned at once.

## Alternatives

- Running every blocking query in a thread: costs a thread switch per query, and an abandoned query would still hold its connection.
- A client-side query timeout that replays: rejected, a write could be applied twice.

## Consequences

There is **no strict end-to-end limit** for a blocking call. If the server's host vanishes, detection takes up to about `network_timeout` where the operating system honours these settings; if the server is alive but slow, only `statement_timeout` ends the call. Async calls can be wrapped in `tokio::time::timeout`; the pool then cancels the query and replaces the connection.

`statement_timeout` and `lock_timeout` use the startup parameter `options`, which some proxies reject.

## Compatibility

Defaults add keepalive to all connections. No signature changes.

## Verification

`session_timeouts_*`, and the pool tests with a server that accepts and stays silent, and with a proxy that freezes.
