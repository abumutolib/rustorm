use std::fmt;

/// Describes a single column in a table schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDef {
    /// Column name in the database
    pub name: String,
    /// SQL type string (e.g., "INTEGER", "TEXT", "SERIAL")
    pub sql_type: String,
    /// Whether this column is the primary key
    pub is_primary_key: bool,
    /// Whether this column is nullable
    pub nullable: bool,
    /// Whether this column is auto-increment (SERIAL/BIGSERIAL)
    pub is_auto_increment: bool,
}

impl fmt::Display for ColumnDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.name, self.sql_type)?;
        if self.is_primary_key {
            write!(f, " PRIMARY KEY")?;
        }
        if !self.nullable && !self.is_primary_key {
            write!(f, " NOT NULL")?;
        }
        Ok(())
    }
}

/// Describes a foreign key constraint on a table.
#[derive(Debug, Clone, PartialEq)]
pub struct ForeignKeyConstraint {
    /// Column on this table
    pub column: String,
    /// Referenced table name
    pub referenced_table: String,
    /// Referenced column name
    pub referenced_column: String,
}

/// Describes the full schema of a single database table.
#[derive(Debug, Clone)]
pub struct TableDef {
    /// Table name
    pub name: String,
    /// Column definitions
    pub columns: Vec<ColumnDef>,
    /// Foreign keys on this table
    pub foreign_keys: Vec<ForeignKeyConstraint>,
}

impl TableDef {
    /// Find a column by name.
    pub fn column(&self, name: &str) -> Option<&ColumnDef> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// Generate the CREATE TABLE SQL statement.
    pub fn to_create_sql(&self) -> String {
        let mut parts: Vec<String> = Vec::new();

        for col in &self.columns {
            let mut col_sql = format!("{} {}", col.name, col.sql_type);
            if col.is_primary_key {
                col_sql.push_str(" PRIMARY KEY");
            }
            if !col.nullable && !col.is_primary_key && !col.is_auto_increment {
                col_sql.push_str(" NOT NULL");
            }
            parts.push(col_sql);
        }

        for fk in &self.foreign_keys {
            parts.push(format!(
                "CONSTRAINT fk_{}_{} FOREIGN KEY ({}) REFERENCES {} ({})",
                self.name, fk.column, fk.column, fk.referenced_table, fk.referenced_column
            ));
        }

        format!(
            "CREATE TABLE IF NOT EXISTS {} (\n  {}\n)",
            self.name,
            parts.join(",\n  ")
        )
    }

    /// Generate the DROP TABLE SQL.
    pub fn to_drop_sql(&self) -> String {
        format!("DROP TABLE IF EXISTS {} CASCADE", self.name)
    }
}

/// Reads the actual schema of a table from the database via `information_schema`.
///
/// Returns `None` if the table does not exist.
pub fn read_table_schema(
    client: &mut postgres::Client,
    table_name: &str,
) -> crate::error::OrmResult<Option<TableDef>> {
    // Check if table exists
    let exists_sql = "SELECT EXISTS (
        SELECT 1 FROM information_schema.tables
        WHERE table_schema = 'public' AND table_name = $1
    )";
    let exists: bool = client.query_one(exists_sql, &[&table_name])?.get(0);
    if !exists {
        return Ok(None);
    }

    // Read columns
    let col_sql = "SELECT column_name, data_type, udt_name, is_nullable, column_default
        FROM information_schema.columns
        WHERE table_schema = 'public' AND table_name = $1
        ORDER BY ordinal_position";
    let col_rows = client.query(col_sql, &[&table_name])?;

    // Read primary key columns
    let pk_sql = "SELECT kcu.column_name
        FROM information_schema.table_constraints tc
        JOIN information_schema.key_column_usage kcu
          ON tc.constraint_name = kcu.constraint_name
        WHERE tc.table_schema = 'public'
          AND tc.table_name = $1
          AND tc.constraint_type = 'PRIMARY KEY'";
    let pk_rows = client.query(pk_sql, &[&table_name])?;
    let pk_columns: Vec<String> = pk_rows.iter().map(|r| r.get::<_, String>(0)).collect();

    let mut columns = Vec::new();
    for row in &col_rows {
        let name: String = row.get("column_name");
        let udt_name: String = row.get("udt_name");
        let is_nullable: String = row.get("is_nullable");
        let default: Option<String> = row.get("column_default");

        let is_pk = pk_columns.contains(&name);
        let is_auto = default
            .as_ref()
            .map(|d| d.contains("nextval"))
            .unwrap_or(false);

        let sql_type = normalize_pg_type(&udt_name, is_auto);

        columns.push(ColumnDef {
            name,
            sql_type,
            is_primary_key: is_pk,
            nullable: is_nullable == "YES",
            is_auto_increment: is_auto,
        });
    }

    // Read foreign keys
    let fk_sql = "SELECT
            kcu.column_name,
            ccu.table_name AS referenced_table,
            ccu.column_name AS referenced_column
        FROM information_schema.table_constraints tc
        JOIN information_schema.key_column_usage kcu
          ON tc.constraint_name = kcu.constraint_name
        JOIN information_schema.constraint_column_usage ccu
          ON tc.constraint_name = ccu.constraint_name
        WHERE tc.table_schema = 'public'
          AND tc.table_name = $1
          AND tc.constraint_type = 'FOREIGN KEY'";
    let fk_rows = client.query(fk_sql, &[&table_name])?;

    let foreign_keys: Vec<ForeignKeyConstraint> = fk_rows
        .iter()
        .map(|r| ForeignKeyConstraint {
            column: r.get("column_name"),
            referenced_table: r.get("referenced_table"),
            referenced_column: r.get("referenced_column"),
        })
        .collect();

    Ok(Some(TableDef {
        name: table_name.to_string(),
        columns,
        foreign_keys,
    }))
}

/// Normalize a PostgreSQL `udt_name` to a canonical SQL type string.
fn normalize_pg_type(udt_name: &str, is_auto: bool) -> String {
    if is_auto {
        return match udt_name {
            "int8" => "BIGSERIAL".to_string(),
            _ => "SERIAL".to_string(),
        };
    }
    match udt_name {
        "int2" => "SMALLINT".to_string(),
        "int4" => "INTEGER".to_string(),
        "int8" => "BIGINT".to_string(),
        "float4" => "REAL".to_string(),
        "float8" => "DOUBLE PRECISION".to_string(),
        "bool" => "BOOLEAN".to_string(),
        "text" => "TEXT".to_string(),
        "varchar" => "VARCHAR".to_string(),
        "timestamp" => "TIMESTAMP".to_string(),
        "timestamptz" => "TIMESTAMPTZ".to_string(),
        "date" => "DATE".to_string(),
        "uuid" => "UUID".to_string(),
        "json" => "JSON".to_string(),
        "jsonb" => "JSONB".to_string(),
        "bytea" => "BYTEA".to_string(),
        other => other.to_uppercase(),
    }
}
