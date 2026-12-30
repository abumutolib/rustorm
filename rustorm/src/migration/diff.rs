use super::operations::MigrationOp;
use super::schema::{ColumnDef, ForeignKeyConstraint, TableDef};
use crate::driver::Driver;
use crate::error::OrmResult;
use crate::sql::ident_parts;

/// Compare a desired (code) table definition against an actual (database) table definition
/// and produce the migration operations needed to bring the database in sync.
///
/// If `actual` is `None`, the table doesn't exist yet and a `CreateTable` op is generated.
/// If `desired` is `None`, the table should be dropped.
///
/// Compared are columns, their types, nullability and declared defaults, the primary key
/// and foreign keys. What cannot be reconciled automatically is returned as
/// [`MigrationOp::Unsupported`]. Not compared: a default that only the database has, `CHECK`
/// and `UNIQUE` constraints, indexes, and constraints that span several columns.
pub fn diff_table(desired: Option<&TableDef>, actual: Option<&TableDef>) -> Vec<MigrationOp> {
    match (desired, actual) {
        (Some(desired), None) => vec![MigrationOp::CreateTable(desired.clone())],
        (None, Some(actual)) => vec![MigrationOp::DropTable {
            table_name: actual.name.clone(),
        }],
        (Some(desired), Some(actual)) => diff_existing(desired, actual),
        (None, None) => Vec::new(),
    }
}

fn diff_existing(desired: &TableDef, actual: &TableDef) -> Vec<MigrationOp> {
    let table_name = &desired.name;
    let mut ops = Vec::new();

    for column in &desired.columns {
        match actual
            .columns
            .iter()
            .find(|a| same_name(&column.name, &a.name))
        {
            None => ops.push(MigrationOp::AddColumn {
                table_name: table_name.clone(),
                column: column.clone(),
            }),
            Some(existing) => diff_column(table_name, column, existing, &mut ops),
        }
    }
    for column in &actual.columns {
        if !desired
            .columns
            .iter()
            .any(|d| same_name(&d.name, &column.name))
        {
            ops.push(MigrationOp::DropColumn {
                table_name: table_name.clone(),
                column_name: exact(&column.name),
            });
        }
    }
    // After dropped columns, which take a primary key on them along.
    ops.extend(diff_primary_key(desired, actual));
    for fk in &desired.foreign_keys {
        if !actual.foreign_keys.iter().any(|a| same_fk(fk, a)) {
            ops.push(MigrationOp::AddForeignKey {
                table_name: table_name.clone(),
                fk: fk.clone(),
            });
        }
    }
    for fk in &actual.foreign_keys {
        // Dropping the column drops its constraint as well.
        let column_stays = desired
            .columns
            .iter()
            .any(|d| same_name(&d.name, &fk.column));
        if column_stays && !desired.foreign_keys.iter().any(|d| same_fk(d, fk)) {
            ops.push(MigrationOp::DropForeignKey {
                table_name: table_name.clone(),
                column: exact(&fk.column),
            });
        }
    }
    ops
}

fn diff_column(table: &str, desired: &ColumnDef, actual: &ColumnDef, ops: &mut Vec<MigrationOp>) {
    let (table_name, column_name) = (table.to_string(), desired.name.clone());
    let new_type = base_type(&desired.sql_type);
    if new_type != base_type(&actual.sql_type) {
        ops.push(MigrationOp::AlterColumnType {
            table_name: table_name.clone(),
            column_name: column_name.clone(),
            new_type,
        });
    }
    // A primary key implies NOT NULL, and adding one sets it.
    if !desired.is_primary_key && desired.nullable != actual.nullable {
        let (table_name, column_name) = (table_name.clone(), column_name.clone());
        ops.push(if desired.nullable {
            MigrationOp::DropNotNull {
                table_name,
                column_name,
            }
        } else {
            MigrationOp::SetNotNull {
                table_name,
                column_name,
            }
        });
    }
    if desired.is_auto_increment && !actual.is_auto_increment {
        ops.push(MigrationOp::Unsupported {
            table_name,
            difference: format!("column {column_name} has no sequence or identity"),
        });
    } else if desired.default.is_some()
        && desired.default.as_deref().map(base_default)
            != actual.default.as_deref().map(base_default)
    {
        ops.push(MigrationOp::SetDefault {
            table_name,
            column_name,
            default: desired.default.clone(),
        });
    }
}

fn diff_primary_key(desired: &TableDef, actual: &TableDef) -> Option<MigrationOp> {
    let key = |table: &TableDef| -> Vec<String> {
        let columns = table.columns.iter().filter(|c| c.is_primary_key);
        columns.map(|c| c.name.clone()).collect()
    };
    let (wanted, found) = (key(desired), key(actual));
    let table_name = desired.name.clone();
    match (wanted.as_slice(), found.as_slice()) {
        ([], []) => None,
        ([wanted], [found]) if same_name(wanted, found) => None,
        ([column], []) => Some(MigrationOp::AddPrimaryKey {
            table_name,
            column_name: column.clone(),
        }),
        ([column], [_]) => Some(MigrationOp::ChangePrimaryKey {
            table_name,
            column_name: column.clone(),
        }),
        _ => Some(MigrationOp::Unsupported {
            table_name,
            difference: format!(
                "primary key ({}) in the database, ({}) in code",
                found.join(", "),
                wanted.join(", ")
            ),
        }),
    }
}

/// A default without the casts, quotes and parentheses PostgreSQL adds or drops:
/// `'x'::text` is `'x'`, `'-1'::integer` is `-1`.
///
/// shortcut: compares text, so an unusual spelling can look different and be set again,
/// which is harmless; let the server deparse both if that becomes a nuisance.
fn base_default(expression: &str) -> String {
    let mut text = expression.trim();
    loop {
        let before = text;
        // A quote is not allowed in the cast, so this never cuts inside a literal.
        let is_type = |cast: &str| {
            !cast.is_empty()
                && cast
                    .chars()
                    .all(|c| c.is_alphanumeric() || " _.()[],\"".contains(c))
        };
        if let Some((value, _)) = text.rsplit_once("::").filter(|(_, cast)| is_type(cast)) {
            text = value.trim();
        }
        let inside = |open, close| text.strip_prefix(open).and_then(|t| t.strip_suffix(close));
        if let Some(inner) = inside('(', ')').filter(|t| !t.contains(['(', ')'])) {
            text = inner.trim();
        } else if let Some(number) = inside('\'', '\'').filter(|t| t.parse::<f64>().is_ok()) {
            text = number;
        }
        if text == before {
            break;
        }
    }
    if text.contains('\'') {
        return text.to_string();
    }
    match text.to_lowercase().as_str() {
        "current_timestamp" => "now()".into(),
        other => other.to_string(),
    }
}

/// Spell a catalog name so that it survives identifier folding.
fn exact(catalog: &str) -> String {
    match ident_parts(catalog) {
        Ok(parts) if parts == [catalog] => catalog.to_string(),
        _ => crate::sql::quote_exact(catalog),
    }
}

/// Whether `declared`, as written in code, denotes the catalog name `actual`.
fn same_name(declared: &str, actual: &str) -> bool {
    declared == actual || ident_parts(declared).is_ok_and(|parts| parts.join(".") == actual)
}

/// One spelling per type. SERIAL is an integer with a default, so it is the same type.
fn base_type(sql_type: &str) -> String {
    let upper = sql_type.trim().to_uppercase().replace(", ", ",");
    let (name, modifier) = match upper.find('(') {
        Some(at) => upper.split_at(at),
        None => (upper.as_str(), ""),
    };
    let name = match name.trim() {
        "SMALLSERIAL" | "INT2" => "SMALLINT",
        "SERIAL" | "INT" | "INT4" => "INTEGER",
        "BIGSERIAL" | "INT8" => "BIGINT",
        "FLOAT4" => "REAL",
        "FLOAT8" => "DOUBLE PRECISION",
        "BOOL" => "BOOLEAN",
        "DECIMAL" => "NUMERIC",
        "CHARACTER VARYING" => "VARCHAR",
        "TIMESTAMP WITH TIME ZONE" => "TIMESTAMPTZ",
        "TIMESTAMP WITHOUT TIME ZONE" => "TIMESTAMP",
        "TIME WITHOUT TIME ZONE" => "TIME",
        other => other,
    };
    format!("{name}{modifier}")
}

fn same_fk(declared: &ForeignKeyConstraint, actual: &ForeignKeyConstraint) -> bool {
    let table = |name: &str| ident_parts(name).ok().and_then(|mut p| p.pop());
    same_name(&declared.column, &actual.column)
        && same_name(&declared.referenced_column, &actual.referenced_column)
        && (same_name(&declared.referenced_table, &actual.referenced_table)
            // `public.users` in code and a visible `users` in the catalog.
            || table(&declared.referenced_table).as_deref() == Some(&actual.referenced_table))
}

/// Convenience: generate a diff for multiple tables at once.
#[cfg(feature = "sync")]
pub fn diff_all(
    desired_tables: &[TableDef],
    client: &mut crate::driver::BlockingClient,
) -> OrmResult<Vec<MigrationOp>> {
    crate::driver::block_ready(diff_tables(desired_tables, client))
}

pub(crate) async fn diff_tables<C: Driver>(
    desired_tables: &[TableDef],
    client: &mut C,
) -> OrmResult<Vec<MigrationOp>> {
    let mut ops = Vec::new();
    for desired in desired_tables {
        let actual = super::schema::load_table(client, &desired.name).await?;
        ops.extend(diff_table(Some(desired), actual.as_ref()));
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migration::operations::MigrationRisk;

    fn table(columns: &[(&str, &str)]) -> TableDef {
        TableDef {
            name: "t".into(),
            columns: columns
                .iter()
                .map(|(name, sql_type)| ColumnDef {
                    name: name.to_string(),
                    sql_type: sql_type.to_string(),
                    is_primary_key: false,
                    nullable: true,
                    is_auto_increment: false,
                    default: None,
                })
                .collect(),
            foreign_keys: vec![],
        }
    }

    #[test]
    fn equivalent_schemas_produce_no_operations() {
        let desired = table(&[("Id", "SMALLSERIAL"), ("amount", "numeric(10, 2)")]);
        let actual = table(&[("id", "SMALLINT"), ("amount", "NUMERIC(10,2)")]);
        assert!(diff_table(Some(&desired), Some(&actual)).is_empty());
    }

    #[test]
    fn defaults_are_compared_without_what_the_server_adds() {
        for (declared, catalog) in [
            ("'x'", "'x'::text"),
            ("''", "''::character varying"),
            ("NOW()", "now()"),
            ("CURRENT_TIMESTAMP", "CURRENT_TIMESTAMP"),
            ("-1", "'-1'::integer"),
            ("(0)", "0"),
            ("'{}'", "'{}'::text[]"),
        ] {
            assert_eq!(base_default(declared), base_default(catalog));
        }
        for (one, other) in [("'a::b'", "'a'"), ("'A'", "'a'"), ("0", "1")] {
            assert_ne!(base_default(one), base_default(other));
        }
    }

    #[test]
    fn a_rename_shows_up_as_a_destructive_drop() {
        let ops = diff_table(
            Some(&table(&[("full_name", "TEXT")])),
            Some(&table(&[("name", "TEXT")])),
        );
        let risks: Vec<_> = ops.iter().map(MigrationOp::risk).collect();
        assert_eq!(risks, [MigrationRisk::Additive, MigrationRisk::Destructive]);
    }
}
