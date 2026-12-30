//! Identifier quoting and the SQL text shared by every write path.

use crate::driver::OwnedParam;
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};

/// Longest identifier PostgreSQL keeps; longer names are silently truncated by the server.
const MAX_IDENT: usize = 63;
/// The wire protocol counts parameters in 16 bits.
pub(crate) const MAX_PARAMS: usize = u16::MAX as usize;

fn invalid(name: &str) -> OrmError {
    OrmError::Validation(format!("invalid SQL identifier {name:?}"))
}

/// Split `a.b` into parts and resolve each to its exact catalog name.
///
/// Plain parts follow PostgreSQL's own rule and fold to lower case; a part
/// written as `"Exact"` keeps its case and may contain any character.
pub(crate) fn ident_parts(name: &str) -> OrmResult<Vec<String>> {
    let mut parts = Vec::new();
    let mut rest = name;
    loop {
        let part;
        if let Some(quoted) = rest.strip_prefix('"') {
            let mut value = String::new();
            let mut chars = quoted.char_indices().peekable();
            let end = loop {
                match chars.next().ok_or_else(|| invalid(name))? {
                    (_, '"') if matches!(chars.peek(), Some((_, '"'))) => {
                        chars.next();
                        value.push('"');
                    }
                    (i, '"') => break i + 1,
                    (_, c) => value.push(c),
                }
            };
            part = value;
            rest = &quoted[end..];
        } else {
            let end = rest.find('.').unwrap_or(rest.len());
            let raw = &rest[..end];
            let valid = raw.chars().enumerate().all(|(i, c)| {
                c == '_' || c.is_alphabetic() || (i > 0 && (c == '$' || c.is_ascii_digit()))
            });
            if !valid {
                return Err(invalid(name));
            }
            part = raw.to_ascii_lowercase();
            rest = &rest[end..];
        }
        if part.is_empty() || part.len() > MAX_IDENT || part.contains('\0') {
            return Err(invalid(name));
        }
        parts.push(part);
        match rest.strip_prefix('.') {
            Some(next) => rest = next,
            None if rest.is_empty() => break,
            None => return Err(invalid(name)),
        }
    }
    if parts.len() > 2 {
        return Err(invalid(name));
    }
    Ok(parts)
}

pub(crate) fn quote_exact(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Validate and quote an identifier, optionally qualified (`schema.table`, `table.column`).
///
/// ```
/// use rustorm::sql::quote_ident;
/// assert_eq!(quote_ident("auth.users").unwrap(), r#""auth"."users""#);
/// assert_eq!(quote_ident("order").unwrap(), r#""order""#);
/// assert!(quote_ident("id; DROP TABLE users").is_err());
/// ```
pub fn quote_ident(name: &str) -> OrmResult<String> {
    let parts = ident_parts(name)?;
    Ok(parts
        .iter()
        .map(|p| quote_exact(p))
        .collect::<Vec<_>>()
        .join("."))
}

/// Escape `%`, `_` and `\` so user input matches literally inside a `LIKE` pattern.
///
/// ```
/// use rustorm::sql::escape_like;
/// assert_eq!(format!("%{}%", escape_like("50%_a")), r"%50\%\_a%");
/// ```
pub fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Byte length of the quoted token (string, identifier, dollar string or comment)
/// at the start of `s`, or `None` if `s` does not start with one.
fn opaque_token_len(s: &str) -> Option<usize> {
    let close = |open: usize, end: &str| {
        s[open..]
            .find(end)
            .map_or(s.len(), |i| open + i + end.len())
    };
    if s.starts_with("--") {
        return Some(close(2, "\n"));
    }
    if s.starts_with("/*") {
        return Some(close(2, "*/"));
    }
    if s.starts_with('"') {
        return Some(close(1, "\""));
    }
    let backslash = s.starts_with("E'") || s.starts_with("e'");
    if backslash || s.starts_with('\'') {
        let mut bytes = s.bytes().enumerate().skip(if backslash { 2 } else { 1 });
        while let Some((i, b)) = bytes.next() {
            match b {
                b'\\' if backslash => {
                    bytes.next();
                }
                // A doubled quote reads as two adjacent literals, which is equivalent here.
                b'\'' => return Some(i + 1),
                _ => {}
            }
        }
        return Some(s.len());
    }
    if let Some(body) = s.strip_prefix('$') {
        let tag = body.find('$')?;
        let valid = body[..tag]
            .chars()
            .enumerate()
            .all(|(i, c)| c == '_' || c.is_alphabetic() || (i > 0 && c.is_ascii_digit()));
        if valid {
            let delimiter = &s[..tag + 2];
            return Some(close(delimiter.len(), delimiter));
        }
    }
    None
}

/// Walk `sql`, handing each quoted token to `opaque` and each run of digits
/// (with the character before it) to `digits`; everything else is copied.
fn rewrite(
    sql: &str,
    opaque: impl Fn(&str, &mut String),
    digits: impl Fn(Option<char>, &str, &mut String),
) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut rest = sql;
    let mut prev: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let in_word = prev.is_some_and(|p| p.is_alphanumeric() || p == '_');
        let opaque_len = if in_word && c != '\'' && c != '"' {
            None
        } else {
            opaque_token_len(rest)
        };
        let len = if let Some(len) = opaque_len {
            opaque(&rest[..len], &mut out);
            len
        } else if c.is_ascii_digit() {
            let len = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            digits(prev, &rest[..len], &mut out);
            len
        } else {
            out.push(c);
            c.len_utf8()
        };
        prev = rest[..len].chars().next_back();
        rest = &rest[len..];
    }
    out
}

/// Replace literals and comments with `?` so SQL text can be logged.
///
/// ```
/// use rustorm::sql::redact_sql;
/// assert_eq!(redact_sql("SELECT * FROM t1 WHERE a = 'x''y' AND b = 42 AND c = $1"),
///            "SELECT * FROM t1 WHERE a = ?? AND b = ? AND c = $1");
/// ```
pub fn redact_sql(sql: &str) -> String {
    rewrite(
        sql,
        |token, out| {
            if token.starts_with('"') {
                out.push_str(token);
            } else {
                out.push('?');
            }
        },
        |prev, digits, out| match prev {
            Some(p) if p.is_alphanumeric() || p == '_' || p == '$' => out.push_str(digits),
            _ => out.push('?'),
        },
    )
}

/// Shift `$n` placeholders by `base`; returns the SQL and the highest original `n`.
pub(crate) fn renumber(sql: &str, base: usize) -> (String, usize) {
    let max = std::cell::Cell::new(0);
    let out = rewrite(
        sql,
        |token, out| out.push_str(token),
        |prev, digits, out| match (prev, digits.parse::<usize>()) {
            (Some('$'), Ok(n)) => {
                max.set(max.get().max(n));
                out.push_str(&(n + base).to_string());
            }
            _ => out.push_str(digits),
        },
    );
    (out, max.get())
}

// ─── Statements ──────────────────────────────────────────────────

/// A write that is ready to execute.
pub(crate) struct Op {
    pub table: &'static str,
    pub operation: &'static str,
    pub sql: String,
    pub params: Vec<OwnedParam>,
    /// Affecting no row means the expected row version is gone.
    pub versioned: bool,
}

impl Op {
    pub fn conflict(&self) -> OrmError {
        OrmError::Concurrency(format!(
            "{} row was modified, deleted or hidden since it was read",
            self.table
        ))
    }
}

pub(crate) fn quoted_columns(columns: &[&str]) -> OrmResult<String> {
    let quoted: OrmResult<Vec<_>> = columns.iter().map(|c| quote_ident(c)).collect();
    Ok(quoted?.join(", "))
}

/// Render conditions as ` WHERE (a) AND (b)`. Each one is parenthesised so that
/// an `OR` inside a raw filter cannot escape the conjunction.
pub(crate) fn where_sql(conditions: &[String]) -> String {
    if conditions.is_empty() {
        return String::new();
    }
    let parts: Vec<_> = conditions.iter().map(|c| format!("({c})")).collect();
    format!(" WHERE {}", parts.join(" AND "))
}

pub(crate) fn insert_sql<T: Entity>(rows: usize) -> OrmResult<String> {
    let table = quote_ident(T::table_name())?;
    let columns = T::insert_columns();
    if columns.is_empty() {
        if rows != 1 {
            return Err(OrmError::Validation(format!(
                "{} has no insertable columns; add rows one at a time",
                T::table_name()
            )));
        }
        return Ok(format!("INSERT INTO {table} DEFAULT VALUES"));
    }
    let mut n = 0;
    let tuples: Vec<String> = (0..rows)
        .map(|_| {
            let row: Vec<String> = columns
                .iter()
                .map(|_| {
                    n += 1;
                    format!("${n}")
                })
                .collect();
            format!("({})", row.join(", "))
        })
        .collect();
    Ok(format!(
        "INSERT INTO {table} ({}) VALUES {}",
        quoted_columns(columns)?,
        tuples.join(", ")
    ))
}

pub(crate) fn insert_op<T: Entity>(entity: &T) -> OrmResult<Op> {
    Ok(Op {
        table: T::table_name(),
        operation: "INSERT",
        sql: insert_sql::<T>(1)?,
        params: entity.insert_params_owned(),
        versioned: false,
    })
}

pub(crate) fn update_op<T: Entity>(entity: &T, filters: &[String]) -> OrmResult<Op> {
    let version = T::row_version_column();
    let mut set = Vec::new();
    let mut params: Vec<OwnedParam> = Vec::new();
    for (column, param) in T::insert_columns().iter().zip(entity.insert_params_owned()) {
        if *column == T::primary_key() || Some(*column) == version {
            continue;
        }
        params.push(param);
        set.push(format!("{} = ${}", quote_ident(column)?, params.len()));
    }
    if set.is_empty() && version.is_none() {
        return Err(OrmError::Validation(format!(
            "{} has no updatable columns",
            T::table_name()
        )));
    }
    let mut conditions = Vec::new();
    params.push(entity.primary_key_value_owned());
    conditions.push(format!(
        "{} = ${}",
        quote_ident(T::primary_key())?,
        params.len()
    ));
    if let Some(version) = version {
        let column = quote_ident(version)?;
        set.push(format!("{column} = {column} + 1"));
        push_version(entity, &column, &mut conditions, &mut params)?;
    }
    // A copy read before the row was deleted must not bring it back; `restore` does that.
    if let Some(deleted) = T::soft_delete_column() {
        conditions.push(format!("{} = false", quote_ident(deleted)?));
    }
    conditions.extend_from_slice(filters);
    Ok(Op {
        table: T::table_name(),
        operation: "UPDATE",
        sql: format!(
            "UPDATE {} SET {}{}",
            quote_ident(T::table_name())?,
            set.join(", "),
            where_sql(&conditions)
        ),
        params,
        versioned: version.is_some(),
    })
}

fn push_version<T: Entity>(
    entity: &T,
    column: &str,
    conditions: &mut Vec<String>,
    params: &mut Vec<OwnedParam>,
) -> OrmResult<()> {
    params.push(entity.row_version_value().ok_or_else(|| {
        OrmError::Validation(format!("{} has no row version value", T::table_name()))
    })?);
    conditions.push(format!("{column} = ${}", params.len()));
    Ok(())
}

/// How a delete treats entities with `#[soft_delete]`.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DeleteMode {
    Respect,
    Force,
    Restore,
}

/// `DELETE FROM t` or its soft-delete equivalent, up to but excluding `WHERE`.
pub(crate) fn delete_head<T: Entity>(mode: DeleteMode) -> OrmResult<(&'static str, String)> {
    let table = quote_ident(T::table_name())?;
    let column = match (mode, T::soft_delete_column()) {
        (DeleteMode::Force, _) | (DeleteMode::Respect, None) => {
            return Ok(("DELETE", format!("DELETE FROM {table}")))
        }
        (DeleteMode::Restore, None) => {
            return Err(OrmError::Validation(
                "restore() is only available for soft-delete entities".into(),
            ))
        }
        (_, Some(column)) => quote_ident(column)?,
    };
    let deleted = mode == DeleteMode::Respect;
    let mut sql = format!("UPDATE {table} SET {column} = {deleted}");
    if let Some(version) = T::row_version_column() {
        // A soft delete is an update: concurrent editors must notice it.
        let version = quote_ident(version)?;
        sql.push_str(&format!(", {version} = {version} + 1"));
    }
    Ok(("UPDATE", sql))
}

/// Delete by primary key. With `entity`, its row version must still match.
pub(crate) fn delete_op<T: Entity>(
    id: OwnedParam,
    entity: Option<&T>,
    filters: &[String],
) -> OrmResult<Op> {
    let (operation, head) = delete_head::<T>(DeleteMode::Respect)?;
    let mut params = vec![id];
    let mut conditions = vec![format!("{} = $1", quote_ident(T::primary_key())?)];
    let mut versioned = false;
    if let (Some(entity), Some(version)) = (entity, T::row_version_column()) {
        push_version(entity, &quote_ident(version)?, &mut conditions, &mut params)?;
        versioned = true;
    }
    conditions.extend_from_slice(filters);
    Ok(Op {
        table: T::table_name(),
        operation,
        sql: head + &where_sql(&conditions),
        params,
        versioned,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_validated_folded_and_quoted() {
        assert_eq!(quote_ident("Users").unwrap(), "\"users\"");
        assert_eq!(quote_ident("\"Users\"").unwrap(), "\"Users\"");
        assert_eq!(quote_ident("s.\"a.b\"").unwrap(), "\"s\".\"a.b\"");
        assert_eq!(quote_ident("\"a\"\"b\"").unwrap(), "\"a\"\"b\"");
        assert_eq!(quote_ident("имя").unwrap(), "\"имя\"");
        for bad in [
            "", ".", "a.", "a.b.c", "a b", "a;b", "1a", "a--", "\"a", "\"a\"b", "a\0", "lower(x)",
            "\"\"",
        ] {
            assert!(quote_ident(bad).is_err(), "{bad:?} must be rejected");
        }
        assert!(quote_ident(&"x".repeat(64)).is_err());
    }

    #[test]
    fn renumbering_skips_quoted_text() {
        let (sql, max) = renumber("a = $1 AND b = '$1' AND \"$1\" = $2 AND c = $$ $1 $$", 3);
        assert_eq!(sql, "a = $4 AND b = '$1' AND \"$1\" = $5 AND c = $$ $1 $$");
        assert_eq!(max, 2);
    }

    #[test]
    fn redaction_removes_every_literal_form() {
        for secret in [
            "SELECT 'hunter2'",
            r"SELECT E'\'hunter2'",
            "SELECT $q$hunter2$q$",
            "SELECT 1 -- hunter2",
            "SELECT /* hunter2 */ 1",
            "SELECT 'unterminated hunter2",
            "SELECT x'hunter2'",
        ] {
            assert!(!redact_sql(secret).contains("hunter2"), "{secret}");
        }
        assert_eq!(
            redact_sql("SELECT \"a1\" LIMIT 10"),
            "SELECT \"a1\" LIMIT ?"
        );
    }
}
