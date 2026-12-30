// No prelude, a renamed crate path, raw identifiers and an own type.
extern crate rustorm as renamed;

#[derive(renamed::Entity)]
#[rustorm(crate = "renamed")]
#[table("app.things")]
struct Thing {
    #[auto_increment]
    id: i64,
    r#type: Option<String>,
    #[sql_type("NUMERIC(10,2)")]
    #[generated]
    price: Option<f64>,
    #[sql_default("now()")]
    #[sql_type("TIMESTAMPTZ")]
    #[generated]
    created: std::time::SystemTime,
    #[not_mapped]
    cache: std::collections::HashMap<String, String>,
}

fn main() {
    use renamed::Entity;
    let table = Thing::table_def();
    assert_eq!(Thing::columns(), ["id", "type", "price", "created"]);
    assert_eq!(Thing::insert_columns(), ["type"]);
    assert_eq!(Thing::TYPE.name(), "type");
    assert!(table.column("id").unwrap().is_primary_key);
    assert_eq!(table.column("price").unwrap().sql_type, "NUMERIC(10,2)");
    assert!(table.column("price").unwrap().nullable);
    assert_eq!(table.column("created").unwrap().default.as_deref(), Some("now()"));
    assert!(table.to_create_sql().contains("TIMESTAMPTZ NOT NULL DEFAULT now()"));
    let _ = |t: Thing| (t.id, t.r#type, t.price, t.created, t.cache);
}
