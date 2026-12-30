# R10 — Testing

93 tests and 26 doctests passed on 2026-12-29. 75 of the tests need PostgreSQL; without a configured server they are reported as ignored. The record replacement scenario ends with exactly one replacement and no lost connection.

Evidence: commands in [docs/testing](../testing/README.md)

Extended later by [R18](R18-LINUX-VALIDATION.md) (Linux) and [R19](R19-RELIABILITY.md) (long-running). There is no fuzz test.
