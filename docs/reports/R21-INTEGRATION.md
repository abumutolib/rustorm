# R21: Integration example

[examples/axum-app](../../examples/axum-app) is a small document service on Axum in the recommended configuration: native async, `time`, verified TLS, `tracing`; neither the blocking driver nor `chrono`.

| Behaviour | Test in `tests/service.rs` |
|---|---|
| Create, read, expire, replace, repeated and foreign idempotency keys, over HTTP | `documents_over_http` |
| 100 concurrent requests from two instances replace a record once | `many_requests_replace_once` |
| A lost answer to `COMMIT` is resolved through the stored receipt, whether or not it was stored | `a_lost_commit_is_resolved_through_the_receipt` |

It also shows pool sizing, server-side timeouts, graceful shutdown, health checks, migrations as a deployment step with `--dry-run`, and error answers without row data. Its README lists the decisions worth copying.

**Not covered:** authentication and rate limiting, which are not a matter for an ORM. No existing service was connected.
