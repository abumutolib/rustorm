# rustorm-security

- There is no switch to skip certificate verification, and none may be added.
- A TLS setting that is not understood is an error, never plain text.
- Errors about configuration must not quote their input.
- PostgreSQL messages contain row values; show only SQLSTATE and object names.
- Extend `redaction.rs` for new events and messages, `tls.rs` for new TLS behaviour.
