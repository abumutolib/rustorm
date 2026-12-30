//! Tables and migrations. Migrations run as a deployment step, not when the service starts:
//! `axum-app migrate --dry-run`, then `axum-app migrate`.
use rustorm::prelude::*;
use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Entity)]
#[table("documents")]
pub struct Document {
    #[primary_key]
    pub id: Uuid,
    pub body: String,
    #[serde(serialize_with = "time::serde::rfc3339::serialize")]
    pub created_at: OffsetDateTime,
    #[serde(serialize_with = "time::serde::rfc3339::serialize")]
    pub expires_at: OffsetDateTime,
    /// The document that took this one's place.
    pub replaced_by: Option<Uuid>,
    #[row_version]
    #[serde(skip)]
    pub version: i32,
}

/// Proof that an operation was carried out, written in the same transaction as its effect.
#[derive(Debug, Clone, Entity)]
#[table("operation_receipts")]
pub struct Receipt {
    #[primary_key]
    pub operation_id: Uuid,
    #[foreign_key("documents", "id")]
    pub old_id: Uuid,
    #[foreign_key("documents", "id")]
    pub new_id: Uuid,
    #[sql_default("now()")]
    #[generated]
    pub carried_out_at: OffsetDateTime,
}

/// Applied migrations are never edited, so the tables of version 1 would be written out here
/// once the entities start to change.
pub fn migrations() -> Vec<Migration> {
    vec![
        Migration::new(
            1,
            "documents and receipts",
            vec![
                MigrationOp::CreateTable(Document::table_def()),
                MigrationOp::CreateTable(Receipt::table_def()),
            ],
        ),
        // The database itself guarantees that a document has one successor at most.
        Migration::new(
            2,
            "one receipt per document",
            vec![MigrationOp::RawSql(
                "CREATE UNIQUE INDEX one_successor ON operation_receipts (old_id)".into(),
            )],
        )
        .allow_raw_sql(),
    ]
}
