# R11 — Benchmarks

Rustorm adds about 100 µs to a single-row read of about 700 to 850 µs. Preparing a statement on every call costs more than Rustorm itself.

Evidence: [results and method](../benchmarks/README.md)

Replaced by [R20](R20-BENCHMARKS.md), measured again with durable commits.
