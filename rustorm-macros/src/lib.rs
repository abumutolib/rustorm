use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, DeriveInput, Data, Fields};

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
#[proc_macro_derive(Entity, attributes(table, primary_key, auto_increment, column, foreign_key))]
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

    for field in fields.iter() {
        let ident = field.ident.as_ref().unwrap().clone();
        let col_name = parse_column_name(field);
        let is_pk = has_attr(&field.attrs, "primary_key");
        let is_auto = has_attr(&field.attrs, "auto_increment");

        all_columns.push(col_name.clone());
        all_idents.push(ident.clone());

        if is_pk {
            pk_column = col_name.clone();
            pk_ident = Some(ident.clone());
        }

        if let Some((ref_table, ref_column)) = parse_foreign_key(&field.attrs) {
            fk_columns.push(col_name.clone());
            fk_ref_tables.push(ref_table);
            fk_ref_columns.push(ref_column);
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
        }
    };

    TokenStream::from(expanded)
}

fn parse_table_name(input: &DeriveInput) -> String {
    for attr in &input.attrs {
        if attr.path().is_ident("table") {
            let lit: syn::LitStr = attr.parse_args()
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
            let lit: syn::LitStr = attr.parse_args()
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
            let args: syn::punctuated::Punctuated<syn::LitStr, syn::Token![,]> =
                attr.parse_args_with(syn::punctuated::Punctuated::parse_terminated)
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
