# Working on Rustorm

The canonical instructions for every AI assistant. `CLAUDE.md`, `GEMINI.md` and
`.github/copilot-instructions.md` only point here.

Rustorm is a general-purpose PostgreSQL ORM with a blocking and an async provider. It
contains nothing specific to an application: no authentication, no tokens, no business entities.

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features                                # no database needed
cargo test --workspace --all-features --tests -- --include-ignored   # see docs/testing/README.md
cargo test -p rustorm --all-features --doc                           # compiles the README too
```

## Rules

1. Write logic once, over the `Driver` trait. Never add a second copy for one provider.
2. Bind values. Quote names with `sql::quote_ident`. Only functions named raw accept SQL.
3. No passwords, values or server messages in `Debug`, `Display`, logs or events.
4. Capacity and transactions are released by drop guards, never by a call that can be skipped.
5. At every `.await`, assume the future is dropped there.
6. Never report an unknown commit as success or failure, and never retry it.
7. A change in behaviour needs a test that fails without it, a changelog line, and, if existing
   code can notice it, a line in the upgrade guide.
8. Test only against disposable servers through `RUSTORM_TEST_SERVER`. Never read `DATABASE_URL`.
9. Do not commit, push, tag, publish or change secrets unless a person asks for it.
10. Report ignored tests as not run.

## Where to look

- Structure and invariants: [docs/architecture](docs/architecture/README.md),
  reasons: [docs/decisions](docs/decisions)
- Code style: [.ai/conventions/rust.md](.ai/conventions/rust.md)
- Task guides: [.ai/skills](.ai/skills) · Roles: [.ai/agents](.ai/agents)
- Order of work: [.ai/workflows/change.md](.ai/workflows/change.md) ·
  Before finishing: [.ai/checklists/review.md](.ai/checklists/review.md)
