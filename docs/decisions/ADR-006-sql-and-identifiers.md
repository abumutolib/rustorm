# ADR-006: SQL generation and identifiers

Status: accepted, 2026-12-29

## Context

Names went into SQL unchecked, so a sort column taken from a request allowed injection. Always quoting names as written would break programs that rely on case folding.

## Decision

Values are always bound. Names are validated, folded to lower case as PostgreSQL does, and then quoted. A name in double quotes keeps its case. Expressions are accepted only by functions whose name says raw. Global filters are wrapped in parentheses.

## Alternatives

- Quoting names as written: breaks `#[table("Users")]` for tables created without quotes.
- A full SQL syntax tree: far more code than the supported statements need.

## Consequences

Expressions in `order_by` or aggregates need raw SQL. Names are checked at run time, and at compile time in attributes.

## Compatibility

See the upgrade guide.

## Verification

`unsafe_or_contradictory_queries_are_rejected`, `identifiers_are_quoted`, unit tests in `sql.rs`.
