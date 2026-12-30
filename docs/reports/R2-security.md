# R2 — Security

Passwords are private and never formatted. Connection strings handle quoting, Unicode and IPv6. TLS is either off or fully verified, with custom roots and client certificates. Decision: [ADR-004](../decisions/ADR-004-tls-and-credentials.md).

Evidence: `tls.rs` (5 tests: valid, unknown authority, wrong host, expired, client certificate, TLS-only server, plain-text server), `config::tests`

Open: TLS is off by default. (System roots are tested since [R17](R17-CORRECTNESS.md).) A password for a local database is in the Git history and must be rotated by its owner.
