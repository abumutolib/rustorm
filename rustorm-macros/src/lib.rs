use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, Data, DeriveInput, Fields};

/// Derive macro for the `Entity` trait.
///
/// # Attributes
/// - `#[table("name")]` — sets the database table name (default: snake_case struct name + "s")
/// - `#[primary_key]` — marks a field as the primary key (default: field named `id`)
/// - `#[auto_increment]` — excludes a field from INSERT columns
/// - `#[column("name")]` — sets a custom column name (default: field name)
///
/// # Example
/// ```ignore
/// #[derive(Entity)]
/// #[table("users")]
/// struct User {
///     #[primary_key]
///     #[auto_increment]
///     id: i32,
///     #[column("user_name")]
///     name: String,
///     email: String,
/// }
/// ```
#[proc_macro_derive(
    Entity,
    attributes(
        table,
        primary_key,
        auto_increment,
        column,
        foreign_key,
        soft_delete,
        row_version
    )
)]
pub fn derive_entity(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    impl_entity(&input)
}

fn impl_entity(input: &DeriveInput) -> TokenStream {
    let name = &input.ident;

    let table_name = parse_table_name(input);

    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => &fields.named,
            _ => panic!("#[derive(Entity)] only supports structs with named fields"),
        },
        _ => panic!("#[derive(Entity)] only supports structs"),
    };

    let mut all_columns: Vec<String> = Vec::new();
    let mut all_idents: Vec<syn::Ident> = Vec::new();
    let mut insert_columns: Vec<String> = Vec::new();
    let mut insert_idents: Vec<syn::Ident> = Vec::new();
    let mut pk_column = String::new();
    let mut pk_ident: Option<syn::Ident> = None;
    let mut fk_columns: Vec<String> = Vec::new();
    let mut fk_ref_tables: Vec<String> = Vec::new();
    let mut fk_ref_columns: Vec<String> = Vec::new();
    let mut col_sql_types: Vec<String> = Vec::new();
    let mut col_nullables: Vec<bool> = Vec::new();
    let mut col_is_pk: Vec<bool> = Vec::new();
    let mut col_is_auto: Vec<bool> = Vec::new();
    let mut row_version_col: Option<String> = None;
    let mut row_version_ident: Option<syn::Ident> = None;

    // Parse struct-level #[soft_delete] / #[soft_delete("column")]
    let soft_delete_col = parse_soft_delete(input);

    for field in fields.iter() {
        let ident = field.ident.as_ref().unwrap().clone();
        let col_name = parse_column_name(field);
        let is_pk = has_attr(&field.attrs, "primary_key");
        let is_auto = has_attr(&field.attrs, "auto_increment");
        let (sql_type, nullable) = rust_type_to_sql(&field.ty, is_auto);

        all_columns.push(col_name.clone());
        all_idents.push(ident.clone());
        col_sql_types.push(sql_type);
        col_nullables.push(nullable);
        col_is_pk.push(is_pk);
        col_is_auto.push(is_auto);

        if is_pk {
            pk_column = col_name.clone();
            pk_ident = Some(ident.clone());
        }

        if let Some((ref_table, ref_column)) = parse_foreign_key(&field.attrs) {
            fk_columns.push(col_name.clone());
            fk_ref_tables.push(ref_table);
            fk_ref_columns.push(ref_column);
        }

        if has_attr(&field.attrs, "row_version") {
            row_version_col = Some(col_name.clone());
            row_version_ident = Some(ident.clone());
        }

        if !is_auto {
            insert_columns.push(col_name);
            insert_idents.push(ident);
        }
    }

    // Default primary key: field named "id"
    if pk_column.is_empty() {
        for (i, ident) in all_idents.iter().enumerate() {
            if *ident == "id" {
                pk_column = all_columns[i].clone();
                pk_ident = Some(ident.clone());
                break;
            }
        }
    }

    // Fallback: use first field as primary key
    if pk_column.is_empty() && !all_columns.is_empty() {
        pk_column = all_columns[0].clone();
        pk_ident = Some(all_idents[0].clone());
    }

    let pk_ident = pk_ident.expect("Entity must have at least one field");

    // Generate soft_delete_column() body
    let soft_delete_body = match &soft_delete_col {
        Some(col) => quote! { Some(#col) },
        None => quote! { None },
    };

    // Generate row_version_column() / row_version_value() body
    let row_version_col_body = match &row_version_col {
        Some(col) => quote! { Some(#col) },
        None => quote! { None },
    };
    let row_version_val_body = match &row_version_ident {
        Some(rv_ident) => quote! {
            Some(Box::new(self.#rv_ident.clone()))
        },
        None => quote! { None },
    };

    let expanded = quote! {
        impl rustorm::Entity for #name {
            fn table_name() -> &'static str {
                #table_name
            }

            fn columns() -> &'static [&'static str] {
                &[#(#all_columns),*]
            }

            fn primary_key() -> &'static str {
                #pk_column
            }

            fn primary_key_value(&self) -> &(dyn rustorm::__private::ToSql + Sync) {
                &self.#pk_ident
            }

            fn insert_columns() -> &'static [&'static str] {
                &[#(#insert_columns),*]
            }

            fn to_params(&self) -> Vec<&(dyn rustorm::__private::ToSql + Sync)> {
                vec![#( &self.#all_idents as &(dyn rustorm::__private::ToSql + Sync) ),*]
            }

            fn insert_params(&self) -> Vec<&(dyn rustorm::__private::ToSql + Sync)> {
                vec![#( &self.#insert_idents as &(dyn rustorm::__private::ToSql + Sync) ),*]
            }

            fn from_row(row: &rustorm::__private::Row) -> Self {
                Self {
                    #( #all_idents: row.get(#all_columns) ),*
                }
            }

            fn insert_params_owned(&self) -> Vec<Box<dyn rustorm::__private::ToSql + Sync + Send>> {
                vec![#( Box::new(self.#insert_idents.clone()) as Box<dyn rustorm::__private::ToSql + Sync + Send> ),*]
            }

            fn primary_key_value_owned(&self) -> Box<dyn rustorm::__private::ToSql + Sync + Send> {
                Box::new(self.#pk_ident.clone())
            }

            fn foreign_keys() -> Vec<rustorm::__private::ForeignKeyDef> {
                vec![
                    #(rustorm::__private::ForeignKeyDef {
                        column: #fk_columns,
                        referenced_table: #fk_ref_tables,
                        referenced_column: #fk_ref_columns,
                    }),*
                ]
            }

            fn table_def() -> rustorm::__private::TableDef {
                rustorm::__private::TableDef {
                    name: #table_name.to_string(),
                    columns: vec![
                        #(rustorm::__private::ColumnDef {
                            name: #all_columns.to_string(),
                            sql_type: #col_sql_types.to_string(),
                            is_primary_key: #col_is_pk,
                            nullable: #col_nullables,
                            is_auto_increment: #col_is_auto,
                        }),*
                    ],
                    foreign_keys: vec![
                        #(rustorm::__private::ForeignKeyConstraint {
                            column: #fk_columns.to_string(),
                            referenced_table: #fk_ref_tables.to_string(),
                            referenced_column: #fk_ref_columns.to_string(),
                        }),*
                    ],
                }
            }

            fn soft_delete_column() -> Option<&'static str> {
                #soft_delete_body
            }

            fn row_version_column() -> Option<&'static str> {
                #row_version_col_body
            }

            fn row_version_value(&self) -> Option<Box<dyn rustorm::__private::ToSql + Sync + Send>> {
                #row_version_val_body
            }
        }
    };

    TokenStream::from(expanded)
}

fn parse_table_name(input: &DeriveInput) -> String {
    for attr in &input.attrs {
        if attr.path().is_ident("table") {
            let lit: syn::LitStr = attr
                .parse_args()
                .expect("#[table] expects a string: #[table(\"table_name\")]");
            return lit.value();
        }
    }
    // Default: snake_case of struct name + "s"
    to_snake_case(&input.ident.to_string()) + "s"
}

fn parse_column_name(field: &syn::Field) -> String {
    for attr in &field.attrs {
        if attr.path().is_ident("column") {
            let lit: syn::LitStr = attr
                .parse_args()
                .expect("#[column] expects a string: #[column(\"col_name\")]");
            return lit.value();
        }
    }
    field.ident.as_ref().unwrap().to_string()
}

fn has_attr(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs.iter().any(|a| a.path().is_ident(name))
}

fn parse_foreign_key(attrs: &[syn::Attribute]) -> Option<(String, String)> {
    for attr in attrs {
        if attr.path().is_ident("foreign_key") {
            let args: syn::punctuated::Punctuated<syn::LitStr, syn::Token![,]> = attr
                .parse_args_with(syn::punctuated::Punctuated::parse_terminated)
                .expect("#[foreign_key] expects: #[foreign_key(\"table\", \"column\")]");
            let args: Vec<String> = args.iter().map(|l| l.value()).collect();
            if args.len() != 2 {
                panic!("#[foreign_key] requires exactly 2 arguments: referenced_table, referenced_column");
            }
            return Some((args[0].clone(), args[1].clone()));
        }
    }
    None
}

/// Map a Rust type AST to a PostgreSQL SQL type string + nullable flag.
fn rust_type_to_sql(ty: &syn::Type, is_auto: bool) -> (String, bool) {
    let type_str = quote!(#ty).to_string().replace(' ', "");

    // Handle Option<T> → nullable
    if let Some(inner) = type_str
        .strip_prefix("Option<")
        .and_then(|s| s.strip_suffix('>'))
    {
        let (sql, _) = map_base_type(inner, is_auto);
        return (sql, true);
    }

    let (sql, nullable) = map_base_type(&type_str, is_auto);
    (sql, nullable)
}

fn map_base_type(type_str: &str, is_auto: bool) -> (String, bool) {
    let sql = match type_str {
        "i16" => {
            if is_auto {
                "SMALLSERIAL"
            } else {
                "SMALLINT"
            }
        }
        "i32" => {
            if is_auto {
                "SERIAL"
            } else {
                "INTEGER"
            }
        }
        "i64" => {
            if is_auto {
                "BIGSERIAL"
            } else {
                "BIGINT"
            }
        }
        "f32" => "REAL",
        "f64" => "DOUBLE PRECISION",
        "bool" => "BOOLEAN",
        "String" => "TEXT",
        "Vec<u8>" => "BYTEA",
        "Uuid" | "uuid::Uuid" => "UUID",
        "DateTime<Utc>"
        | "chrono::DateTime<Utc>"
        | "DateTime<chrono::Utc>"
        | "chrono::DateTime<chrono::Utc>" => "TIMESTAMPTZ",
        "NaiveDateTime" | "chrono::NaiveDateTime" => "TIMESTAMP",
        _ => "TEXT", // fallback
    };
    (sql.to_string(), false)
}

/// Parse #[soft_delete] or #[soft_delete("column_name")] from struct-level attributes.
fn parse_soft_delete(input: &DeriveInput) -> Option<String> {
    for attr in &input.attrs {
        if attr.path().is_ident("soft_delete") {
            // Try to parse argument: #[soft_delete("column_name")]
            if let Ok(lit) = attr.parse_args::<syn::LitStr>() {
                return Some(lit.value());
            }
            // No argument: default to "is_deleted"
            return Some("is_deleted".to_string());
        }
    }
    None
}

fn to_snake_case(s: &str) -> String {
    let mut result = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            result.push('_');
        }
        result.push(c.to_ascii_lowercase());
    }
    result
}
