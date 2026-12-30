# Making a change

1. Read the code you will touch and every caller of it.
2. Write a test that fails. If both providers are affected, add it to `tests/scenarios/mod.rs`.
3. Make the smallest change that passes.
4. Run format, clippy, the affected suites, and the doctests. For pool or transaction changes,
   repeat the concurrency suites several times.
5. Update changelog, upgrade guide, README and, for a changed decision, the ADR.
6. Go through the [review checklist](../checklists/review.md).
