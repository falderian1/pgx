//! Readable schema diff between two live connections.

use crate::{error::DbError, exec::DbConnection};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ColumnSnapshot {
    pub data_type: String,
    pub nullable: bool,
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableSnapshot {
    pub columns: BTreeMap<String, ColumnSnapshot>,
    pub indexes: BTreeMap<String, String>,
    pub constraints: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SchemaSnapshot {
    pub tables: BTreeMap<String, TableSnapshot>,
}

fn cell(row: &[Option<String>], columns: &[String], name: &str) -> String {
    columns
        .iter()
        .position(|column| column == name)
        .and_then(|index| row.get(index))
        .and_then(|value| value.clone())
        .unwrap_or_default()
}

impl DbConnection {
    /// Load tables/columns/indexes/constraints for a readable schema diff.
    pub async fn load_schema_snapshot(&self) -> Result<SchemaSnapshot, DbError> {
        const USER_NS: &str = "n.nspname <> 'pg_catalog' \
             AND n.nspname <> 'information_schema' \
             AND left(n.nspname, 3) <> 'pg_'";
        let columns_sql = format!(
            "SELECT n.nspname AS schema, c.relname AS table, a.attname AS col, \
                    pg_catalog.format_type(a.atttypid, a.atttypmod) AS typ, \
                    a.attnotnull AS not_null, \
                    pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS default_expr \
             FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             LEFT JOIN pg_catalog.pg_attribute a \
               ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
             LEFT JOIN pg_catalog.pg_attrdef d \
               ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE {USER_NS} AND c.relkind IN ('r','p','f','v','m') \
             ORDER BY 1, 2, a.attnum"
        );
        let indexes_sql = format!(
            "SELECT n.nspname AS schema, c.relname AS table, i.relname AS name, \
                    pg_catalog.pg_get_indexdef(i.oid) AS definition \
             FROM pg_catalog.pg_index x \
             JOIN pg_catalog.pg_class c ON c.oid = x.indrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_catalog.pg_class i ON i.oid = x.indexrelid \
             WHERE {USER_NS} ORDER BY 1, 2, 3"
        );
        let constraints_sql = format!(
            "SELECT n.nspname AS schema, c.relname AS table, con.conname AS name, \
                    pg_catalog.pg_get_constraintdef(con.oid) AS definition \
             FROM pg_catalog.pg_constraint con \
             JOIN pg_catalog.pg_class c ON c.oid = con.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE {USER_NS} AND con.contype IN ('p','u','f','c','x') \
             ORDER BY 1, 2, 3"
        );
        let column_sets = self.run(&columns_sql, 100_000).await?;
        let index_sets = self.run(&indexes_sql, 100_000).await?;
        let constraint_sets = self.run(&constraints_sql, 100_000).await?;
        let mut snapshot = SchemaSnapshot::default();
        if let Some(set) = column_sets.first() {
            for row in &set.rows {
                let schema = cell(row, &set.columns, "schema");
                let table = cell(row, &set.columns, "table");
                if schema.is_empty() || table.is_empty() {
                    continue;
                }
                let entry = snapshot
                    .tables
                    .entry(format!("{schema}.{table}"))
                    .or_default();
                let col = cell(row, &set.columns, "col");
                if !col.is_empty() {
                    let not_null = cell(row, &set.columns, "not_null");
                    let default = cell(row, &set.columns, "default_expr");
                    entry.columns.insert(
                        col,
                        ColumnSnapshot {
                            data_type: cell(row, &set.columns, "typ"),
                            nullable: !(not_null.eq_ignore_ascii_case("t") || not_null == "true"),
                            default: (!default.is_empty()).then_some(default),
                        },
                    );
                }
            }
        }
        if let Some(set) = index_sets.first() {
            for row in &set.rows {
                let schema = cell(row, &set.columns, "schema");
                let table = cell(row, &set.columns, "table");
                let name = cell(row, &set.columns, "name");
                if schema.is_empty() || table.is_empty() || name.is_empty() {
                    continue;
                }
                snapshot
                    .tables
                    .entry(format!("{schema}.{table}"))
                    .or_default()
                    .indexes
                    .insert(name, cell(row, &set.columns, "definition"));
            }
        }
        if let Some(set) = constraint_sets.first() {
            for row in &set.rows {
                let schema = cell(row, &set.columns, "schema");
                let table = cell(row, &set.columns, "table");
                let name = cell(row, &set.columns, "name");
                if schema.is_empty() || table.is_empty() || name.is_empty() {
                    continue;
                }
                snapshot
                    .tables
                    .entry(format!("{schema}.{table}"))
                    .or_default()
                    .constraints
                    .insert(name, cell(row, &set.columns, "definition"));
            }
        }
        Ok(snapshot)
    }
}

fn column_text(column: &ColumnSnapshot) -> String {
    let null = if column.nullable { "null" } else { "not null" };
    match &column.default {
        Some(default) => format!("{} {null} default {default}", column.data_type),
        None => format!("{} {null}", column.data_type),
    }
}

/// Produce a readable text diff (`-` left only, `+` right only, `~` changed).
pub fn diff(
    left: &SchemaSnapshot,
    right: &SchemaSnapshot,
    left_label: &str,
    right_label: &str,
) -> String {
    let mut out = format!("schema diff: {left_label} -> {right_label}\n");
    let mut changed = false;
    let keys: std::collections::BTreeSet<&String> =
        left.tables.keys().chain(right.tables.keys()).collect();
    for table in keys {
        match (left.tables.get(table), right.tables.get(table)) {
            (None, Some(_)) => {
                changed = true;
                out.push_str(&format!("+ table {table}\n"));
            }
            (Some(_), None) => {
                changed = true;
                out.push_str(&format!("- table {table}\n"));
            }
            (Some(a), Some(b)) => {
                let mut table_lines = Vec::new();
                for name in a.columns.keys().chain(b.columns.keys()) {
                    match (a.columns.get(name), b.columns.get(name)) {
                        (None, Some(col)) => {
                            table_lines.push(format!("  + column {name} {}\n", column_text(col)))
                        }
                        (Some(col), None) => {
                            table_lines.push(format!("  - column {name} {}\n", column_text(col)))
                        }
                        (Some(old), Some(new)) if old != new => table_lines.push(format!(
                            "  ~ column {name}: {} -> {}\n",
                            column_text(old),
                            column_text(new)
                        )),
                        _ => {}
                    }
                }
                for name in a.indexes.keys().chain(b.indexes.keys()) {
                    match (a.indexes.get(name), b.indexes.get(name)) {
                        (None, Some(definition)) => {
                            table_lines.push(format!("  + index {name}: {definition}\n"))
                        }
                        (Some(definition), None) => {
                            table_lines.push(format!("  - index {name}: {definition}\n"))
                        }
                        (Some(old), Some(new)) if old != new => {
                            table_lines.push(format!("  ~ index {name}: {old} -> {new}\n"))
                        }
                        _ => {}
                    }
                }
                for name in a.constraints.keys().chain(b.constraints.keys()) {
                    match (a.constraints.get(name), b.constraints.get(name)) {
                        (None, Some(definition)) => {
                            table_lines.push(format!("  + constraint {name}: {definition}\n"))
                        }
                        (Some(definition), None) => {
                            table_lines.push(format!("  - constraint {name}: {definition}\n"))
                        }
                        (Some(old), Some(new)) if old != new => {
                            table_lines.push(format!("  ~ constraint {name}: {old} -> {new}\n"))
                        }
                        _ => {}
                    }
                }
                if !table_lines.is_empty() {
                    changed = true;
                    out.push_str(&format!("  {table}\n"));
                    for line in table_lines {
                        out.push_str(&line);
                    }
                }
            }
            (None, None) => {}
        }
    }
    if !changed {
        out.push_str("no differences\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(data_type: &str, nullable: bool) -> ColumnSnapshot {
        ColumnSnapshot {
            data_type: data_type.into(),
            nullable,
            default: None,
        }
    }

    #[test]
    fn diff_reports_added_removed_changed() {
        let mut left = SchemaSnapshot::default();
        let mut users = TableSnapshot::default();
        users.columns.insert("id".into(), column("integer", false));
        users.columns.insert("legacy".into(), column("text", true));
        users.indexes.insert(
            "users_id_idx".into(),
            "CREATE INDEX users_id_idx ON public.users USING btree (id)".into(),
        );
        left.tables.insert("public.users".into(), users);

        let mut right = SchemaSnapshot::default();
        let mut users = TableSnapshot::default();
        users.columns.insert("id".into(), column("bigint", false));
        users.columns.insert("email".into(), column("text", true));
        users
            .constraints
            .insert("users_email_key".into(), "UNIQUE (email)".into());
        right.tables.insert("public.users".into(), users);
        let mut orders = TableSnapshot::default();
        orders.columns.insert("id".into(), column("integer", false));
        right.tables.insert("public.orders".into(), orders);

        let text = diff(&left, &right, "prod", "dev");
        assert!(text.contains("+ table public.orders"));
        assert!(text.contains("  + column email text null"));
        assert!(text.contains("  - column legacy text null"));
        assert!(text.contains("  ~ column id: integer not null -> bigint not null"));
        assert!(text.contains("  - index users_id_idx"));
        assert!(text.contains("  + constraint users_email_key: UNIQUE (email)"));
        assert!(!text.contains("no differences"));
    }

    #[test]
    fn identical_snapshots_report_no_differences() {
        let mut snap = SchemaSnapshot::default();
        snap.tables
            .insert("public.t".into(), TableSnapshot::default());
        assert!(diff(&snap, &snap, "a", "b").contains("no differences"));
    }
}
