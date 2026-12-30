# R0 — Baseline

The baseline commit `6684f3e` built cleanly, and its two integration tests and two doctests passed, but none used a database. A program run against a private PostgreSQL 16.15 reproduced the defects marked *Confirmed* in the audit. Eight findings are P0. All existing features were kept.

Evidence: [audit](../audits/R0-BASELINE-AUDIT.md)

Open: findings marked *Read* follow from the code only.
