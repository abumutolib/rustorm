/// PostgreSQL column types for schema generation.
///
/// Used in migration/schema generation (Phase 5) to map Rust types
/// to their corresponding PostgreSQL column definitions.
pub enum PgColumnType {
    SmallInt,
    Integer,
    BigInt,
    Serial,
    BigSerial,
    Text,
    Varchar(u32),
    Boolean,
    Real,
    DoublePrecision,
    Timestamp,
    TimestampTz,
    Date,
    Uuid,
    Json,
    Jsonb,
    Bytea,
}

impl PgColumnType {
    /// Returns the SQL type keyword.
    pub fn sql_type(&self) -> &'static str {
        match self {
            PgColumnType::SmallInt => "SMALLINT",
            PgColumnType::Integer => "INTEGER",
            PgColumnType::BigInt => "BIGINT",
            PgColumnType::Serial => "SERIAL",
            PgColumnType::BigSerial => "BIGSERIAL",
            PgColumnType::Text => "TEXT",
            PgColumnType::Varchar(_) => "VARCHAR",
            PgColumnType::Boolean => "BOOLEAN",
            PgColumnType::Real => "REAL",
            PgColumnType::DoublePrecision => "DOUBLE PRECISION",
            PgColumnType::Timestamp => "TIMESTAMP",
            PgColumnType::TimestampTz => "TIMESTAMPTZ",
            PgColumnType::Date => "DATE",
            PgColumnType::Uuid => "UUID",
            PgColumnType::Json => "JSON",
            PgColumnType::Jsonb => "JSONB",
            PgColumnType::Bytea => "BYTEA",
        }
    }

    /// Returns the full SQL column definition (e.g., `VARCHAR(255)`).
    pub fn to_sql_definition(&self) -> String {
        match self {
            PgColumnType::Varchar(n) => format!("VARCHAR({})", n),
            other => other.sql_type().to_string(),
        }
    }
}

/// Trait for mapping Rust types to PostgreSQL column types.
///
/// Used during schema/migration generation to determine
/// the appropriate PostgreSQL type for each struct field.
pub trait TypeMapping {
    fn pg_type() -> PgColumnType;
}

impl TypeMapping for i16 {
    fn pg_type() -> PgColumnType {
        PgColumnType::SmallInt
    }
}
impl TypeMapping for i32 {
    fn pg_type() -> PgColumnType {
        PgColumnType::Integer
    }
}
impl TypeMapping for i64 {
    fn pg_type() -> PgColumnType {
        PgColumnType::BigInt
    }
}
impl TypeMapping for f32 {
    fn pg_type() -> PgColumnType {
        PgColumnType::Real
    }
}
impl TypeMapping for f64 {
    fn pg_type() -> PgColumnType {
        PgColumnType::DoublePrecision
    }
}
impl TypeMapping for bool {
    fn pg_type() -> PgColumnType {
        PgColumnType::Boolean
    }
}
impl TypeMapping for String {
    fn pg_type() -> PgColumnType {
        PgColumnType::Text
    }
}
impl TypeMapping for Vec<u8> {
    fn pg_type() -> PgColumnType {
        PgColumnType::Bytea
    }
}
impl TypeMapping for uuid::Uuid {
    fn pg_type() -> PgColumnType {
        PgColumnType::Uuid
    }
}
impl TypeMapping for chrono::DateTime<chrono::Utc> {
    fn pg_type() -> PgColumnType {
        PgColumnType::TimestampTz
    }
}
impl TypeMapping for chrono::NaiveDateTime {
    fn pg_type() -> PgColumnType {
        PgColumnType::Timestamp
    }
}
