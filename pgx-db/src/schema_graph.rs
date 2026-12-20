//! Schema map data: tables, columns, and foreign-key edges for the terminal
//! schema graph view.

use crate::{error::DbError, exec::DbConnection};
use serde::{Deserialize, Serialize};

const GRAPH_CAP: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphColumn {
    pub name: String,
    pub data_type: String,
    pub pk: bool,
    pub nullable: bool,
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphTable {
    pub schema: String,
    pub name: String,
    pub columns: Vec<GraphColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from_schema: String,
    pub from_table: String,
    pub from_column: String,
    pub to_schema: String,
    pub to_table: String,
    pub to_column: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaGraph {
    pub tables: Vec<GraphTable>,
    pub edges: Vec<GraphEdge>,
}

impl SchemaGraph {
    pub fn find_table(&self, schema: &str, name: &str) -> Option<&GraphTable> {
        self.tables
            .iter()
            .find(|table| table.schema == schema && table.name == name)
    }

    /// Foreign-key edges touching a table (outgoing and incoming).
    pub fn edges_for(&self, schema: &str, name: &str) -> Vec<&GraphEdge> {
        self.edges
            .iter()
            .filter(|edge| {
                (edge.from_schema == schema && edge.from_table == name)
                    || (edge.to_schema == schema && edge.to_table == name)
            })
            .collect()
    }
}

const USER_NS: &str = "n.nspname <> 'pg_catalog' \
     AND n.nspname <> 'information_schema' \
     AND left(n.nspname, 3) <> 'pg_'";

impl DbConnection {
    /// Load user tables/views, their columns, and foreign-key relationships.
    pub async fn load_schema_graph(&self) -> Result<SchemaGraph, DbError> {
        let rel_sql = format!(
            "SELECT n.nspname AS schema, c.relname AS table, \
                    a.attname AS col, \
                    pg_catalog.format_type(a.atttypid, a.atttypmod) AS typ, \
                    a.attnotnull AS not_null, \
                    pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS default_expr, \
                    EXISTS ( \
                        SELECT 1 FROM pg_catalog.pg_constraint pk \
                        WHERE pk.conrelid = c.oid AND pk.contype = 'p' \
                          AND a.attnum = ANY(pk.conkey) \
                    ) AS pk \
             FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             LEFT JOIN pg_catalog.pg_attribute a \
               ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
             LEFT JOIN pg_catalog.pg_attrdef d \
               ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE {USER_NS} AND c.relkind IN ('r','p','f','v','m') \
             ORDER BY n.nspname, c.relname, a.attnum"
        );
        let edge_sql = "SELECT sn.nspname AS from_schema, sc.relname AS from_table, \
                    sa.attname AS from_column, \
                    tn.nspname AS to_schema, tc.relname AS to_table, \
                    ta.attname AS to_column \
             FROM pg_catalog.pg_constraint con \
             JOIN pg_catalog.pg_class sc ON sc.oid = con.conrelid \
             JOIN pg_catalog.pg_namespace sn ON sn.oid = sc.relnamespace \
             JOIN pg_catalog.pg_class tc ON tc.oid = con.confrelid \
             JOIN pg_catalog.pg_namespace tn ON tn.oid = tc.relnamespace \
             JOIN unnest(con.conkey) WITH ORDINALITY AS fk(attnum, ord) ON true \
             JOIN unnest(con.confkey) WITH ORDINALITY AS pk(attnum, ord) \
               ON fk.ord = pk.ord \
             JOIN pg_catalog.pg_attribute sa \
               ON sa.attrelid = con.conrelid AND sa.attnum = fk.attnum \
             JOIN pg_catalog.pg_attribute ta \
               ON ta.attrelid = con.confrelid AND ta.attnum = pk.attnum \
             WHERE con.contype = 'f' \
               AND left(sn.nspname, 3) <> 'pg_' \
               AND sn.nspname <> 'information_schema' \
             ORDER BY 1, 2, 3, 4, 5, 6";

        let rel_sets = self.run(&rel_sql, GRAPH_CAP).await?;
        let edge_sets = self.run(edge_sql, GRAPH_CAP).await?;
        let tables = rel_sets
            .first()
            .map(|set| parse_tables(&set.rows, &set.columns))
            .unwrap_or_default();
        let edges = edge_sets
            .first()
            .map(|set| parse_edges(&set.rows, &set.columns))
            .unwrap_or_default();
        Ok(SchemaGraph { tables, edges })
    }
}

fn cell(row: &[Option<String>], columns: &[String], name: &str) -> String {
    columns
        .iter()
        .position(|column| column == name)
        .and_then(|index| row.get(index))
        .and_then(|value| value.clone())
        .unwrap_or_default()
}

fn parse_tables(rows: &[Vec<Option<String>>], columns: &[String]) -> Vec<GraphTable> {
    let mut tables: Vec<GraphTable> = Vec::new();
    for row in rows {
        let schema = cell(row, columns, "schema");
        let table = cell(row, columns, "table");
        if schema.is_empty() || table.is_empty() {
            continue;
        }
        let index = match tables
            .iter()
            .position(|entry| entry.schema == schema && entry.name == table)
        {
            Some(index) => index,
            None => {
                tables.push(GraphTable {
                    schema,
                    name: table,
                    columns: Vec::new(),
                });
                tables.len() - 1
            }
        };
        let col = cell(row, columns, "col");
        if !col.is_empty() {
            let not_null = cell(row, columns, "not_null");
            let is_not_null = not_null.eq_ignore_ascii_case("t") || not_null == "true";
            let default = cell(row, columns, "default_expr");
            tables[index].columns.push(GraphColumn {
                name: col,
                data_type: cell(row, columns, "typ"),
                pk: cell(row, columns, "pk").eq_ignore_ascii_case("t")
                    || cell(row, columns, "pk") == "true",
                nullable: !is_not_null,
                default: (!default.is_empty()).then_some(default),
            });
        }
    }
    tables
}

fn parse_edges(rows: &[Vec<Option<String>>], columns: &[String]) -> Vec<GraphEdge> {
    rows.iter()
        .filter_map(|row| {
            let edge = GraphEdge {
                from_schema: cell(row, columns, "from_schema"),
                from_table: cell(row, columns, "from_table"),
                from_column: cell(row, columns, "from_column"),
                to_schema: cell(row, columns, "to_schema"),
                to_table: cell(row, columns, "to_table"),
                to_column: cell(row, columns, "to_column"),
            };
            (!edge.from_table.is_empty() && !edge.to_table.is_empty()).then_some(edge)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn row(values: &[Option<&str>]) -> Vec<Option<String>> {
        values.iter().map(|v| v.map(str::to_owned)).collect()
    }

    #[test]
    fn builds_tables_columns_and_edges() {
        let table_cols = cols(&[
            "schema",
            "table",
            "col",
            "typ",
            "pk",
            "not_null",
            "default_expr",
        ]);
        let table_rows = vec![
            row(&[
                Some("public"),
                Some("users"),
                Some("id"),
                Some("integer"),
                Some("t"),
                Some("t"),
                Some("nextval('users_id_seq'::regclass)"),
            ]),
            row(&[
                Some("public"),
                Some("users"),
                Some("name"),
                Some("text"),
                Some("f"),
                Some("f"),
                None,
            ]),
            row(&[
                Some("public"),
                Some("orders"),
                Some("user_id"),
                Some("integer"),
                Some("f"),
                Some("t"),
                None,
            ]),
        ];
        let edge_cols = cols(&[
            "from_schema",
            "from_table",
            "from_column",
            "to_schema",
            "to_table",
            "to_column",
        ]);
        let edge_rows = vec![row(&[
            Some("public"),
            Some("orders"),
            Some("user_id"),
            Some("public"),
            Some("users"),
            Some("id"),
        ])];
        let graph = SchemaGraph {
            tables: parse_tables(&table_rows, &table_cols),
            edges: parse_edges(&edge_rows, &edge_cols),
        };
        assert_eq!(graph.tables.len(), 2);
        assert_eq!(graph.tables[0].name, "users");
        assert!(graph.tables[0].columns[0].pk);
        assert!(!graph.tables[0].columns[0].nullable);
        assert_eq!(
            graph.tables[0].columns[0].default.as_deref(),
            Some("nextval('users_id_seq'::regclass)")
        );
        assert!(!graph.tables[0].columns[1].pk);
        assert!(graph.tables[0].columns[1].nullable);
        assert_eq!(graph.tables[0].columns[1].default, None);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges_for("public", "users").len(), 1);
        assert_eq!(graph.edges_for("public", "orders").len(), 1);
        assert!(graph.find_table("public", "orders").is_some());
    }

    #[test]
    fn empty_rows_produce_empty_graph() {
        assert!(parse_tables(&[], &cols(&["schema", "table"])).is_empty());
        assert!(parse_edges(&[], &cols(&["from_table"])).is_empty());
    }
}
