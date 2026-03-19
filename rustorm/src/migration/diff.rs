use super::schema::{ForeignKeyConstraint, TableDef};
use super::operations::MigrationOp;

/// Compare a desired (code) table definition against an actual (database) table definition
/// and produce the migration operations needed to bring the database in sync.
///
/// If `actual` is `None`, the table doesn't exist yet and a `CreateTable` op is generated.
/// If `desired` is `None`, the table should be dropped.
pub fn diff_table(
    desired: Option<&TableDef>,
    actual: Option<&TableDef>,
) -> Vec<MigrationOp> {
    match (desired, actual) {
        // Table doesn't exist → create it
        (Some(desired), None) => {
            vec![MigrationOp::CreateTable(desired.clone())]
        }

        // Table should not exist → drop it
        (None, Some(actual)) => {
            vec![MigrationOp::DropTable {
                table_name: actual.name.clone(),
            }]
        }

        // Both exist → diff columns and foreign keys
        (Some(desired), Some(actual)) => {
            let mut ops = Vec::new();
            let table = &desired.name;

            // Columns to add (in desired but not in actual)
            for col in &desired.columns {
                if actual.column(&col.name).is_none() {
                    ops.push(MigrationOp::AddColumn {
                        table_name: table.clone(),
                        column: col.clone(),
                    });
                }
            }

            // Columns to drop (in actual but not in desired)
            for col in &actual.columns {
                if desired.column(&col.name).is_none() {
                    ops.push(MigrationOp::DropColumn {
                        table_name: table.clone(),
                        column_name: col.name.clone(),
                    });
                }
            }

            // Column type changes
            for desired_col in &desired.columns {
                if let Some(actual_col) = actual.column(&desired_col.name) {
                    if !types_compatible(&desired_col.sql_type, &actual_col.sql_type) {
                        ops.push(MigrationOp::AlterColumnType {
                            table_name: table.clone(),
                            column_name: desired_col.name.clone(),
                            new_type: desired_col.sql_type.clone(),
                        });
                    }
                }
            }

            // Foreign keys to add
            for fk in &desired.foreign_keys {
                if !has_fk(&actual.foreign_keys, fk) {
                    ops.push(MigrationOp::AddForeignKey {
                        table_name: table.clone(),
                        fk: fk.clone(),
                    });
                }
            }

            // Foreign keys to drop
            for fk in &actual.foreign_keys {
                if !has_fk(&desired.foreign_keys, fk) {
                    ops.push(MigrationOp::DropForeignKey {
                        table_name: table.clone(),
                        column: fk.column.clone(),
                    });
                }
            }

            ops
        }

        // Neither exists — nothing to do
        (None, None) => Vec::new(),
    }
}

/// Check if a column type rename is compatible (e.g., SERIAL ↔ INTEGER are equivalent
/// because SERIAL is just INTEGER with a default sequence).
fn types_compatible(desired: &str, actual: &str) -> bool {
    if desired == actual {
        return true;
    }
    // SERIAL is really INTEGER + sequence
    let d = match desired {
        "SERIAL" => "INTEGER",
        "BIGSERIAL" => "BIGINT",
        _ => desired,
    };
    let a = match actual {
        "SERIAL" => "INTEGER",
        "BIGSERIAL" => "BIGINT",
        _ => actual,
    };
    d == a
}

fn has_fk(fks: &[ForeignKeyConstraint], target: &ForeignKeyConstraint) -> bool {
    fks.iter().any(|fk| {
        fk.column == target.column
            && fk.referenced_table == target.referenced_table
            && fk.referenced_column == target.referenced_column
    })
}

/// Convenience: generate a diff for multiple tables at once.
///
/// `desired` is a list of entity-defined tables (from code).
/// `client` is used to read the actual schema from the database.
pub fn diff_all(
    desired_tables: &[TableDef],
    client: &mut postgres::Client,
) -> crate::error::OrmResult<Vec<MigrationOp>> {
    let mut all_ops = Vec::new();

    for desired in desired_tables {
        let actual = super::schema::read_table_schema(client, &desired.name)?;
        let ops = diff_table(Some(desired), actual.as_ref());
        all_ops.extend(ops);
    }

    Ok(all_ops)
}
