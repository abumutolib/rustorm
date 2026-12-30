/// PostgreSQL column types for schema generation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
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
    Time,
    Uuid,
    Json,
    Jsonb,
    Bytea,
    Numeric,
    SmallSerial,
    Array(Box<PgColumnType>),
}

impl PgColumnType {
    /// Returns the SQL type keyword; for arrays, that of the element.
    pub fn sql_type(&self) -> &'static str {
        match self {
            PgColumnType::SmallInt => "SMALLINT",
            PgColumnType::Integer => "INTEGER",
            PgColumnType::BigInt => "BIGINT",
            PgColumnType::SmallSerial => "SMALLSERIAL",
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
            PgColumnType::Time => "TIME",
            PgColumnType::Uuid => "UUID",
            PgColumnType::Json => "JSON",
            PgColumnType::Jsonb => "JSONB",
            PgColumnType::Bytea => "BYTEA",
            PgColumnType::Numeric => "NUMERIC",
            PgColumnType::Array(element) => element.sql_type(),
        }
    }

    /// Returns the full SQL column definition (e.g., `VARCHAR(255)`, `TEXT[]`).
    pub fn to_sql_definition(&self) -> String {
        match self {
            PgColumnType::Varchar(n) => format!("VARCHAR({n})"),
            PgColumnType::Array(element) => format!("{}[]", element.to_sql_definition()),
            other => other.sql_type().to_string(),
        }
    }
}

/// Maps a Rust type to the PostgreSQL type used in generated schemas.
///
/// Implement it for your own types, or give the field `#[sql_type("...")]`. A field of any other
/// type does not compile:
///
/// ```compile_fail,E0277
/// struct Custom;
///
/// #[derive(rustorm::Entity)]
/// struct Item {
///     id: i32,
///     custom: Custom,
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no known PostgreSQL column type",
    label = "unsupported entity field type",
    note = "add `#[sql_type(\"...\")]` to the field, or implement `rustorm::types::TypeMapping`"
)]
pub trait TypeMapping {
    /// Whether the column accepts NULL.
    const NULLABLE: bool = false;

    fn pg_type() -> PgColumnType;
}

impl<T: TypeMapping> TypeMapping for Option<T> {
    const NULLABLE: bool = true;
    fn pg_type() -> PgColumnType {
        T::pg_type()
    }
}

macro_rules! map_types {
    ($($(#[$cfg:meta])* $rust:ty => $pg:ident),* $(,)?) => {$(
        $(#[$cfg])*
        impl TypeMapping for $rust {
            fn pg_type() -> PgColumnType {
                PgColumnType::$pg
            }
        }
        $(#[$cfg])*
        impl TypeMapping for Vec<$rust> {
            fn pg_type() -> PgColumnType {
                PgColumnType::Array(Box::new(PgColumnType::$pg))
            }
        }
    )*};
}
map_types! {
    i16 => SmallInt,
    i32 => Integer,
    i64 => BigInt,
    f32 => Real,
    f64 => DoublePrecision,
    bool => Boolean,
    String => Text,
    Vec<u8> => Bytea,
    uuid::Uuid => Uuid,
    #[cfg(feature = "time")] time::OffsetDateTime => TimestampTz,
    #[cfg(feature = "time")] time::PrimitiveDateTime => Timestamp,
    #[cfg(feature = "time")] time::Date => Date,
    #[cfg(feature = "time")] time::Time => Time,
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Utc> => TimestampTz,
    #[cfg(feature = "chrono")] chrono::NaiveDateTime => Timestamp,
    #[cfg(feature = "chrono")] chrono::NaiveDate => Date,
    #[cfg(feature = "chrono")] chrono::NaiveTime => Time,
    #[cfg(feature = "json")] serde_json::Value => Jsonb,
    #[cfg(feature = "decimal")] rust_decimal::Decimal => Numeric,
}

/// The column type of a derived field.
#[doc(hidden)]
pub fn column_type<T: TypeMapping>(auto_increment: bool) -> String {
    let pg_type = T::pg_type();
    match (auto_increment, &pg_type) {
        (true, PgColumnType::SmallInt) => PgColumnType::SmallSerial,
        (true, PgColumnType::Integer) => PgColumnType::Serial,
        (true, PgColumnType::BigInt) => PgColumnType::BigSerial,
        _ => pg_type,
    }
    .to_sql_definition()
}
