# Changelog

## 0.2.0

- Add PostgreSQL UUID support for `Uuid` and `Option<Uuid>` entity fields.
- Add `TIMESTAMPTZ` support for `DateTime<Utc>` and nullable timestamps.
- Add `TIMESTAMP` support for `NaiveDateTime`.
- Generalize primary-key lookup, delete, restore, and range-delete operations while preserving integer-key compatibility.

