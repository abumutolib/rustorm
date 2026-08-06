use chrono::{DateTime, NaiveDateTime, Utc};
use rustorm::prelude::*;
use rustorm::types::{PgColumnType, TypeMapping};
use uuid::Uuid;

#[derive(Debug, Clone, Entity)]
#[table("uuid_entities")]
struct UuidEntity {
    #[primary_key]
    id: Uuid,
    created_at: DateTime<Utc>,
    updated_at: Option<DateTime<Utc>>,
    local_time: NaiveDateTime,
    parent_id: Option<Uuid>,
}

#[derive(Debug, Clone, Entity)]
#[table("integer_entities")]
struct IntegerEntity {
    #[primary_key]
    id: i32,
    name: String,
}

#[test]
fn maps_uuid_and_time_types_for_schema_generation() {
    let table = UuidEntity::table_def();
    let column = |name: &str| {
        table
            .columns
            .iter()
            .find(|column| column.name == name)
            .expect("column should exist")
    };

    assert_eq!(column("id").sql_type, "UUID");
    assert!(!column("id").nullable);
    assert_eq!(column("created_at").sql_type, "TIMESTAMPTZ");
    assert_eq!(column("updated_at").sql_type, "TIMESTAMPTZ");
    assert!(column("updated_at").nullable);
    assert_eq!(column("local_time").sql_type, "TIMESTAMP");
    assert_eq!(column("parent_id").sql_type, "UUID");
    assert!(column("parent_id").nullable);
}

#[test]
fn exposes_type_mapping_for_uuid_and_chrono() {
    assert!(matches!(Uuid::pg_type(), PgColumnType::Uuid));
    assert!(matches!(
        DateTime::<Utc>::pg_type(),
        PgColumnType::TimestampTz
    ));
    assert!(matches!(NaiveDateTime::pg_type(), PgColumnType::Timestamp));
}

// These functions are compile-time compatibility checks. They deliberately do
// not run because a DbSet requires a live PostgreSQL client.
#[allow(dead_code)]
fn uuid_primary_key_operations(set: &mut DbSet<'_, UuidEntity>, first: Uuid, second: Uuid) {
    let _ = set.find(first);
    let _ = set.remove(first);
    let _ = set.force_remove(first);
    let _ = set.restore(first);
    let _ = set.remove_range(&[first, second]);
}

#[allow(dead_code)]
fn integer_primary_key_compatibility(set: &mut DbSet<'_, IntegerEntity>) {
    let _ = set.find(1);
    let _ = set.remove(1);
    let _ = set.remove_range(&[1, 2]);
}
