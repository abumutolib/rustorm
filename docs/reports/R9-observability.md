# R9 — Observability

Interceptors see every statement. The `tracing` feature emits statement, pool and transaction events without SQL, values or server messages. Decision: [ADR-009](../decisions/ADR-009-observability.md).

Evidence: `redaction.rs` searches the output at the most detailed level

Open: the log test uses the blocking provider; the events of the async pool were not inspected.
