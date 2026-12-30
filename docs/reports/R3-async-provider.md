# R3 — Async provider

One core serves both providers, without `spawn_blocking`. The async side has a context, sets, queries, transactions, relations, migrations, raw SQL and a pool. Decision: [ADR-001](../decisions/ADR-001-provider-architecture.md).

Evidence: 21 scenarios run with the same assertions on both providers

Open: none known.
