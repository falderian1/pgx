//! Schema browser catalog: nodes, listing, and `\d+`-style detail.
//!
//! All queries go through [`DbConnection::run`] against `pg_catalog`. SQL is
//! built with safely quoted string literals via [`quote`]; no parameter binding
//! is available on the simple-query path.

use crate::{error::DbError, exec::DbConnection};
use serde::{Deserialize, Serialize};

/// Cap used for all catalog queries; catalogs are small but can be wide.
const CATALOG_CAP: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    Schema,
    Table,
    View,
    MatView,
    Function,
    Sequence,
    Type,
    Column,
    Index,
    Constraint,
    Trigger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogNode {
    /// Stable path id, e.g. `public.users` or `public.users.id`.
    pub id: String,
    pub parent: Option<String>,
    pub kind: NodeKind,
    pub label: String,
    pub has_children: bool,
}

/// Double single quotes and wrap in `'...'` for safe SQL string interpolation.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push('\'');
        }
        out.push(ch);
    }
    out.push('\'');
    out
}

/// Column index lookup by name.
fn col_idx(columns: &[String], name: &str) -> Option<usize> {
    columns.iter().position(|c| c == name)
}

/// Fetch a string cell by column name.
fn cell_str(row: &[Option<String>], columns: &[String], name: &str) -> Option<String> {
    let idx = col_idx(columns, name)?;
    row.get(idx).and_then(|v| v.clone())
}

pub fn make_node(
    id: String,
    parent: Option<String>,
    kind: NodeKind,
    label: String,
    has_children: bool,
) -> CatalogNode {
    CatalogNode {
        id,
        parent,
        kind,
        label,
        has_children,
    }
}

/// Parse `ns`/`name` rows into Schema nodes (id = label = `name`).
fn parse_schemas(rows: &[Vec<Option<String>>], columns: &[String]) -> Vec<CatalogNode> {
    rows.iter()
        .filter_map(|row| {
            let name = cell_str(row, columns, "name")?;
            Some(make_node(name.clone(), None, NodeKind::Schema, name, true))
        })
        .collect()
}

/// Parse `ns`/`name`/`kind` rows into children of `parent`.
///
/// `kind` is a single-char relkind code; `col` is `"columns"` for the column
/// pass (kind Column) or the relkind code otherwise.
fn parse_children(
    rows: &[Vec<Option<String>>],
    columns: &[String],
    parent: &CatalogNode,
    col: &str,
) -> Vec<CatalogNode> {
    let mut nodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let name = match cell_str(row, columns, "name") {
            Some(n) => n,
            None => continue,
        };
        let ns = cell_str(row, columns, "ns").unwrap_or_else(|| parent.id.clone());
        let kind = if col == "columns" {
            NodeKind::Column
        } else {
            match cell_str(row, columns, "kind").as_deref() {
                Some("r") => NodeKind::Table,
                Some("v") => NodeKind::View,
                Some("m") => NodeKind::MatView,
                Some("S") => NodeKind::Sequence,
                Some("f") => NodeKind::Function,
                Some("t") => NodeKind::Type,
                Some("i") | Some("I") => NodeKind::Index,
                Some("c") => NodeKind::Constraint,
                Some("g") => NodeKind::Trigger,
                _ => NodeKind::Table,
            }
        };
        // A relation's primary-key index and constraint share a name; keep
        // their ids distinct so tree selection targets the right row.
        let id = match kind {
            NodeKind::Index => format!("{ns}.{name}#i"),
            NodeKind::Constraint => format!("{ns}.{name}#c"),
            NodeKind::Trigger => format!("{ns}.{name}#g"),
            _ => format!("{ns}.{name}"),
        };
        let has_children = matches!(kind, NodeKind::Table | NodeKind::View | NodeKind::MatView);
        if !seen.insert(id.clone()) {
            continue;
        }
        nodes.push(make_node(
            id,
            Some(parent.id.clone()),
            kind,
            name,
            has_children,
        ));
    }
    nodes
}

/// Deterministic order: by id, then label.
fn sort_nodes(nodes: &mut [CatalogNode]) {
    nodes.sort_by(|a, b| a.id.cmp(&b.id).then(a.label.cmp(&b.label)));
}

impl DbConnection {
    /// List user schemas (excludes `pg_catalog`, `information_schema`, `pg_*`).
    pub async fn list_schemas(&self) -> Result<Vec<CatalogNode>, DbError> {
        let sql = "SELECT n.nspname AS name \
                   FROM pg_catalog.pg_namespace n \
                   WHERE n.nspname <> 'pg_catalog' \
                     AND n.nspname <> 'information_schema' \
                     AND left(n.nspname, 3) <> 'pg_' \
                   ORDER BY n.nspname";
        let sets = self.run(sql, CATALOG_CAP).await?;
        let mut nodes = Vec::new();
        if let Some(set) = sets.first() {
            nodes = parse_schemas(&set.rows, &set.columns);
        }
        sort_nodes(&mut nodes);
        Ok(nodes)
    }

    /// Load the whole completion catalog in bulk: schemas, relations,
    /// functions, types and columns. Used once on connect/refresh so
    /// autocomplete works before the user expands anything in the tree.
    pub async fn load_catalog(&self) -> Result<Vec<CatalogNode>, DbError> {
        const USER_NS: &str = "n.nspname <> 'pg_catalog' \
             AND n.nspname <> 'information_schema' \
             AND left(n.nspname, 3) <> 'pg_'";
        let mut nodes = self.list_schemas().await?;
        let queries = [
            format!(
                "SELECT n.nspname AS ns, c.relname AS name, c.relkind AS kind \
                 FROM pg_catalog.pg_class c \
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                 WHERE {USER_NS} AND c.relkind IN ('r','v','m','S','p','f') \
                 ORDER BY n.nspname, c.relname"
            ),
            format!(
                "SELECT n.nspname AS ns, p.proname AS name, 'f' AS kind \
                 FROM pg_catalog.pg_proc p \
                 JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
                 WHERE {USER_NS} ORDER BY n.nspname, p.proname"
            ),
            format!(
                "SELECT n.nspname AS ns, t.typname AS name, 't' AS kind \
                 FROM pg_catalog.pg_type t \
                 JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace \
                 LEFT JOIN pg_catalog.pg_class c ON c.oid = t.typrelid \
                 WHERE {USER_NS} \
                   AND (t.typtype IN ('e','d') OR (t.typtype = 'c' AND c.relkind = 'c')) \
                 ORDER BY n.nspname, t.typname"
            ),
            format!(
                "SELECT n.nspname AS ns, c.relname AS rel, a.attname AS name \
                 FROM pg_catalog.pg_attribute a \
                 JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                 WHERE {USER_NS} AND a.attnum > 0 AND NOT a.attisdropped \
                   AND c.relkind IN ('r','v','m','f','p') \
                 ORDER BY n.nspname, c.relname, a.attnum"
            ),
        ];
        for (index, sql) in queries.iter().enumerate() {
            let sets = self.run(sql, CATALOG_CAP).await?;
            if let Some(set) = sets.first() {
                if index == 3 {
                    nodes.extend(parse_bulk_columns(&set.rows, &set.columns));
                } else {
                    nodes.extend(parse_bulk_relations(&set.rows, &set.columns));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        nodes.retain(|node| seen.insert(node.id.clone()));
        sort_nodes(&mut nodes);
        Ok(nodes)
    }

    /// List children of `parent`, dispatching on [`parent.kind`](CatalogNode::kind).
    pub async fn list_children(&self, parent: &CatalogNode) -> Result<Vec<CatalogNode>, DbError> {
        match parent.kind {
            NodeKind::Schema => self.list_schema_children(parent).await,
            NodeKind::Table | NodeKind::View | NodeKind::MatView => {
                self.list_relation_children(parent).await
            }
            _ => Ok(Vec::new()),
        }
    }

    async fn list_schema_children(
        &self,
        parent: &CatalogNode,
    ) -> Result<Vec<CatalogNode>, DbError> {
        let schema = quote(&parent.label);
        let rel_sql = format!(
            "SELECT c.relname AS name, c.relkind AS kind, {schema} AS ns \
             FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = {schema} \
               AND c.relkind IN ('r','v','m','S','p','f') \
             ORDER BY c.relname"
        );
        let func_sql = format!(
            "SELECT p.proname AS name, 'f' AS kind, {schema} AS ns \
             FROM pg_catalog.pg_proc p \
             JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
             WHERE n.nspname = {schema} \
             ORDER BY p.proname"
        );
        let type_sql = format!(
            "SELECT t.typname AS name, 't' AS kind, {schema} AS ns \
             FROM pg_catalog.pg_type t \
             JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace \
             LEFT JOIN pg_catalog.pg_class c ON c.oid = t.typrelid \
             WHERE n.nspname = {schema} \
               AND (t.typtype IN ('e','d') OR (t.typtype = 'c' AND c.relkind = 'c')) \
             ORDER BY t.typname"
        );

        let mut nodes = Vec::new();
        for sql in [rel_sql, func_sql, type_sql] {
            let sets = self.run(&sql, CATALOG_CAP).await?;
            if let Some(set) = sets.first() {
                nodes.extend(parse_children(&set.rows, &set.columns, parent, "rel"));
            }
        }
        sort_nodes(&mut nodes);
        Ok(nodes)
    }

    async fn list_relation_children(
        &self,
        parent: &CatalogNode,
    ) -> Result<Vec<CatalogNode>, DbError> {
        // Columns.
        let col_sql = format!(
            "SELECT a.attname AS name, {parent_id} AS ns \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relname = {relname} AND n.nspname = {schema} \
               AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum",
            parent_id = quote(&parent.id),
            relname = quote(&parent.label),
            schema = quote(parent_id_schema(&parent.id)),
        );
        // Indexes.
        let idx_sql = format!(
            "SELECT ic.relname AS name, 'i' AS kind, {parent_id} AS ns \
             FROM pg_catalog.pg_index i \
             JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid \
             JOIN pg_catalog.pg_class tc ON tc.oid = i.indrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = tc.relnamespace \
             WHERE tc.relname = {relname} AND n.nspname = {schema} \
             ORDER BY ic.relname",
            parent_id = quote(&parent.id),
            relname = quote(&parent.label),
            schema = quote(parent_id_schema(&parent.id)),
        );
        // Constraints.
        let con_sql = format!(
            "SELECT con.conname AS name, 'c' AS kind, {parent_id} AS ns \
             FROM pg_catalog.pg_constraint con \
             JOIN pg_catalog.pg_class c ON c.oid = con.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relname = {relname} AND n.nspname = {schema} \
             ORDER BY con.conname",
            parent_id = quote(&parent.id),
            relname = quote(&parent.label),
            schema = quote(parent_id_schema(&parent.id)),
        );
        // Triggers.
        let trg_sql = format!(
            "SELECT tg.tgname AS name, 'g' AS kind, {parent_id} AS ns \
             FROM pg_catalog.pg_trigger tg \
             JOIN pg_catalog.pg_class c ON c.oid = tg.tgrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relname = {relname} AND n.nspname = {schema} \
               AND NOT tg.tgisinternal \
             ORDER BY tg.tgname",
            parent_id = quote(&parent.id),
            relname = quote(&parent.label),
            schema = quote(parent_id_schema(&parent.id)),
        );

        let mut nodes = Vec::new();
        // Columns use a two-column shape (name, ns); parse via columns mode.
        let sets = self.run(&col_sql, CATALOG_CAP).await?;
        if let Some(set) = sets.first() {
            nodes.extend(parse_columns(&set.rows, &set.columns, parent));
        }
        for sql in [idx_sql, con_sql, trg_sql] {
            let sets = self.run(&sql, CATALOG_CAP).await?;
            if let Some(set) = sets.first() {
                nodes.extend(parse_children(&set.rows, &set.columns, parent, "rel"));
            }
        }
        sort_nodes(&mut nodes);
        Ok(nodes)
    }

    /// psql `\d+`-style plain-text summary for a relation.
    pub async fn detail(&self, node: &CatalogNode) -> Result<String, DbError> {
        match node.kind {
            NodeKind::Table | NodeKind::View | NodeKind::MatView => {
                self.relation_detail(node, true).await
            }
            _ => Ok(format!("{} {}", node.label, kind_word(&node.kind))),
        }
    }

    /// `\d [name]` / `\d+ [name]`: detail for a possibly schema-qualified
    /// relation name, resolving `search_path` when the schema is omitted.
    /// Errors when no such relation exists.
    pub async fn detail_by_name(
        &self,
        schema: Option<&str>,
        relname: &str,
        plus: bool,
    ) -> Result<String, DbError> {
        let (schema, relname) = match schema {
            Some(schema) => (schema.to_owned(), relname.to_owned()),
            None => self.resolve_relation(relname).await?,
        };
        let rel = self.relation_kind(&schema, &relname).await?;
        let node = make_node(format!("{schema}.{relname}"), None, rel, relname, false);
        self.relation_detail(&node, plus).await
    }

    /// Resolve an unqualified relation name through `search_path`.
    async fn resolve_relation(&self, relname: &str) -> Result<(String, String), DbError> {
        let sql = format!(
            "SELECT n.nspname AS schema, c.relname AS name \
             FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.oid = {}::regclass",
            quote(relname)
        );
        let sets = self.run(&sql, CATALOG_CAP).await?;
        let found = sets.first().and_then(|set| {
            let row = set.rows.first()?;
            Some((
                cell_str(row, &set.columns, "schema").unwrap_or_default(),
                cell_str(row, &set.columns, "name").unwrap_or_default(),
            ))
        });
        found.ok_or_else(|| DbError::msg(format!("relation \"{relname}\" not found")))
    }

    /// Relation kind for a qualified name; errors when the relation is absent.
    async fn relation_kind(&self, schema: &str, relname: &str) -> Result<NodeKind, DbError> {
        let sql = format!(
            "SELECT c.relkind AS kind \
             FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relname = {relname} AND n.nspname = {schema}",
            relname = quote(relname),
            schema = quote(schema),
        );
        let sets = self.run(&sql, CATALOG_CAP).await?;
        let kind = sets
            .first()
            .map(|set| (set.rows.first(), &set.columns))
            .and_then(|(row, columns)| row.map(|row| (row, columns)))
            .and_then(|(row, columns)| cell_str(row, columns, "kind"))
            .unwrap_or_default();
        match kind.as_str() {
            "r" | "p" | "f" => Ok(NodeKind::Table),
            "v" => Ok(NodeKind::View),
            "m" => Ok(NodeKind::MatView),
            "S" => Ok(NodeKind::Sequence),
            _ => Err(DbError::msg(format!(
                "relation \"{schema}.{relname}\" not found"
            ))),
        }
    }

    async fn relation_detail(&self, node: &CatalogNode, plus: bool) -> Result<String, DbError> {
        let schema = quote(parent_id_schema(&node.id));
        let relname = quote(&node.label);
        let mut out = String::new();
        out.push_str(&format!(
            "{} {}.{}\n",
            kind_word(&node.kind),
            parent_id_schema(&node.id),
            node.label
        ));

        // Columns.
        let col_sql = format!(
            "SELECT a.attname AS name, \
                    pg_catalog.format_type(a.atttypid, a.atttypmod) AS typ, \
                    CASE WHEN a.attnotnull THEN 'not null' ELSE '' END AS nullable, \
                    pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS default \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             LEFT JOIN pg_catalog.pg_attrdef d \
               ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE c.relname = {relname} AND n.nspname = {schema} \
               AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum",
            relname = relname,
            schema = schema,
        );
        let sets = self.run(&col_sql, CATALOG_CAP).await?;
        if let Some(set) = sets.first() {
            let rows: Vec<[String; 4]> = set
                .rows
                .iter()
                .map(|row| {
                    [
                        cell_str(row, &set.columns, "name").unwrap_or_default(),
                        cell_str(row, &set.columns, "typ").unwrap_or_default(),
                        cell_str(row, &set.columns, "nullable").unwrap_or_default(),
                        cell_str(row, &set.columns, "default").unwrap_or_default(),
                    ]
                })
                .collect();
            out.push_str(&format_relation_columns(&rows));
        }

        // Indexes.
        let idx_sql = format!(
            "SELECT ic.relname AS name, \
                    pg_catalog.pg_get_indexdef(i.indexrelid) AS def \
             FROM pg_catalog.pg_index i \
             JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid \
             JOIN pg_catalog.pg_class tc ON tc.oid = i.indrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = tc.relnamespace \
             WHERE tc.relname = {relname} AND n.nspname = {schema} \
             ORDER BY ic.relname",
            relname = relname,
            schema = schema,
        );
        let sets = self.run(&idx_sql, CATALOG_CAP).await?;
        if let Some(set) = sets.first()
            && !set.rows.is_empty()
        {
            out.push_str("Indexes:\n");
            for row in &set.rows {
                let def = cell_str(row, &set.columns, "def").unwrap_or_default();
                push_indented(&mut out, &def);
            }
        }

        // Constraints.
        let con_sql = format!(
            "SELECT con.conname AS name, con.contype AS typ, \
                    pg_catalog.pg_get_constraintdef(con.oid) AS def \
             FROM pg_catalog.pg_constraint con \
             JOIN pg_catalog.pg_class c ON c.oid = con.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relname = {relname} AND n.nspname = {schema} \
             ORDER BY con.conname",
            relname = relname,
            schema = schema,
        );
        let sets = self.run(&con_sql, CATALOG_CAP).await?;
        if let Some(set) = sets.first() {
            append_constraints(&mut out, &set.rows, &set.columns);
        }

        // Total relation size (psql shows it for `\d+` on non-empty relations).
        if plus {
            let size_sql = format!(
                "SELECT pg_catalog.pg_size_pretty( \
                        pg_catalog.pg_total_relation_size(c.oid)) AS total \
                 FROM pg_catalog.pg_class c \
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                 WHERE c.relname = {relname} AND n.nspname = {schema}",
                relname = relname,
                schema = schema,
            );
            let sets = self.run(&size_sql, CATALOG_CAP).await?;
            if let Some(set) = sets.first()
                && let Some(row) = set.rows.first()
                && let Some(total) = cell_str(row, &set.columns, "total")
                && total != "0 bytes"
            {
                out.push_str(&format!("Total size: {total}\n"));
            }
        }

        Ok(out)
    }
}

/// Render relation columns as readable per-column cards. Long defaults are
/// wrapped so they do not push the whole table off-screen.
fn format_relation_columns(rows: &[[String; 4]]) -> String {
    let mut out = String::from("Columns:\n");
    for row in rows {
        out.push_str(&format!("  {}\n", row[0]));
        out.push_str(&format!("    type:    {}\n", row[1]));
        let nullable = if row[2].is_empty() {
            "nullable"
        } else {
            row[2].as_str()
        };
        out.push_str(&format!("    null:    {nullable}\n"));
        if !row[3].is_empty() {
            out.push_str("    default: ");
            push_wrapped(&mut out, &row[3], "             ", 96);
        }
    }
    out
}

/// Append `value` with line wrapping. First line continues after the caller's
/// prefix; continuation lines use `indent`.
fn push_wrapped(out: &mut String, value: &str, indent: &str, width: usize) {
    let width = width.max(24);
    let mut current = String::new();
    let mut line_len = 0usize;
    let mut first = true;
    let flush = |out: &mut String, current: &mut String, first: &mut bool| {
        if *first {
            *first = false;
        } else {
            out.push_str(indent);
        }
        out.push_str(current);
        out.push('\n');
        current.clear();
    };
    for word in value.split_whitespace() {
        let word_len = word.chars().count();
        let extra = usize::from(!current.is_empty());
        if line_len + extra + word_len > width && !current.is_empty() {
            flush(out, &mut current, &mut first);
            line_len = 0;
        }
        if word_len > width && current.is_empty() {
            let mut chunk = String::new();
            for ch in word.chars() {
                chunk.push(ch);
                if chunk.chars().count() >= width {
                    current = std::mem::take(&mut chunk);
                    flush(out, &mut current, &mut first);
                    line_len = 0;
                }
            }
            if !chunk.is_empty() {
                current = chunk;
                line_len = current.chars().count();
            }
            continue;
        }
        if !current.is_empty() {
            current.push(' ');
            line_len += 1;
        }
        current.push_str(word);
        line_len += word_len;
    }
    if !current.is_empty() {
        flush(out, &mut current, &mut first);
    }
}

/// Append a wrapped entry under a section heading (`Indexes:`, etc.).
fn push_indented(out: &mut String, value: &str) {
    out.push_str("  ");
    push_wrapped(out, value, "    ", 96);
}

/// Append non-FK constraints under `Constraints:` and FKs under
/// `Foreign-key constraints:`.
fn append_constraints(out: &mut String, rows: &[Vec<Option<String>>], columns: &[String]) {
    let mut others = Vec::new();
    let mut foreign = Vec::new();
    for row in rows {
        let kind = cell_str(row, columns, "typ").unwrap_or_default();
        let def = cell_str(row, columns, "def").unwrap_or_default();
        if kind == "f" {
            foreign.push(def);
        } else {
            others.push(def);
        }
    }
    if !others.is_empty() {
        out.push_str("Constraints:\n");
        for def in others {
            push_indented(out, &def);
        }
    }
    if !foreign.is_empty() {
        out.push_str("Foreign-key constraints:\n");
        for def in foreign {
            push_indented(out, &def);
        }
    }
}

/// Schema portion of a path id (`public.users` -> `public`).
fn parent_id_schema(id: &str) -> &str {
    id.split_once('.').map(|(s, _)| s).unwrap_or(id)
}

fn kind_word(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Schema => "schema",
        NodeKind::Table => "table",
        NodeKind::View => "view",
        NodeKind::MatView => "materialized view",
        NodeKind::Function => "function",
        NodeKind::Sequence => "sequence",
        NodeKind::Type => "type",
        NodeKind::Column => "column",
        NodeKind::Index => "index",
        NodeKind::Constraint => "constraint",
        NodeKind::Trigger => "trigger",
    }
}

/// Parse two-column (`name`, `ns`) rows into Column nodes.
fn parse_columns(
    rows: &[Vec<Option<String>>],
    columns: &[String],
    parent: &CatalogNode,
) -> Vec<CatalogNode> {
    rows.iter()
        .filter_map(|row| {
            let name = cell_str(row, columns, "name")?;
            let ns = cell_str(row, columns, "ns").unwrap_or_else(|| parent.id.clone());
            Some(make_node(
                format!("{ns}.{name}"),
                Some(parent.id.clone()),
                NodeKind::Column,
                name,
                false,
            ))
        })
        .collect()
}

/// Parse bulk `ns`, `name`, `kind` rows into schema children.
fn parse_bulk_relations(rows: &[Vec<Option<String>>], columns: &[String]) -> Vec<CatalogNode> {
    rows.iter()
        .filter_map(|row| {
            let ns = cell_str(row, columns, "ns")?;
            let name = cell_str(row, columns, "name")?;
            let kind = match cell_str(row, columns, "kind").as_deref() {
                Some("v") => NodeKind::View,
                Some("m") => NodeKind::MatView,
                Some("S") => NodeKind::Sequence,
                Some("f") => NodeKind::Function,
                Some("t") => NodeKind::Type,
                _ => NodeKind::Table,
            };
            let has_children = matches!(kind, NodeKind::Table | NodeKind::View | NodeKind::MatView);
            Some(make_node(
                format!("{ns}.{name}"),
                Some(ns),
                kind,
                name,
                has_children,
            ))
        })
        .collect()
}

/// Parse bulk `ns`, `rel`, `name` rows into Column nodes.
fn parse_bulk_columns(rows: &[Vec<Option<String>>], columns: &[String]) -> Vec<CatalogNode> {
    rows.iter()
        .filter_map(|row| {
            let ns = cell_str(row, columns, "ns")?;
            let rel = cell_str(row, columns, "rel")?;
            let name = cell_str(row, columns, "name")?;
            let relation = format!("{ns}.{rel}");
            Some(make_node(
                format!("{relation}.{name}"),
                Some(relation),
                NodeKind::Column,
                name,
                false,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    fn row(vals: &[&str]) -> Vec<Option<String>> {
        vals.iter().map(|v| Some((*v).to_owned())).collect()
    }

    #[test]
    fn quote_plain() {
        assert_eq!(quote("public"), "'public'");
    }

    #[test]
    fn quote_doubles_single_quotes() {
        assert_eq!(quote("o'brien"), "'o''brien'");
    }

    #[test]
    fn quote_empty() {
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn parse_schemas_skips_none_names() {
        let columns = cols(&["name"]);
        let rows = vec![row(&["public"]), vec![None], row(&["private"])];
        let nodes = parse_schemas(&rows, &columns);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id, "public");
        assert_eq!(nodes[0].kind, NodeKind::Schema);
        assert!(nodes[0].has_children);
        assert_eq!(nodes[1].id, "private");
    }

    #[test]
    fn parse_children_maps_relkinds() {
        let columns = cols(&["name", "kind", "ns"]);
        let rows = vec![
            row(&["users", "r", "public"]),
            row(&["user_view", "v", "public"]),
            row(&["mat", "m", "public"]),
            row(&["seq", "S", "public"]),
        ];
        let parent = make_node(
            "public".into(),
            None,
            NodeKind::Schema,
            "public".into(),
            true,
        );
        let nodes = parse_children(&rows, &columns, &parent, "rel");
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[0].kind, NodeKind::Table);
        assert_eq!(nodes[0].id, "public.users");
        assert_eq!(nodes[0].parent.as_deref(), Some("public"));
        assert!(nodes[0].has_children);
        assert_eq!(nodes[1].kind, NodeKind::View);
        assert_eq!(nodes[2].kind, NodeKind::MatView);
        assert_eq!(nodes[3].kind, NodeKind::Sequence);
        assert!(!nodes[3].has_children);
    }

    #[test]
    fn relation_child_ids_distinguish_index_and_constraint() {
        let columns = cols(&["name", "kind", "ns"]);
        let rows = vec![row(&["users_pkey", "i", "fixture.users"])];
        let parent = make_node(
            "fixture.users".into(),
            Some("fixture".into()),
            NodeKind::Table,
            "users".into(),
            true,
        );
        let indexes = parse_children(&rows, &columns, &parent, "rel");
        let constraint_rows = vec![row(&["users_pkey", "c", "fixture.users"])];
        let constraints = parse_children(&constraint_rows, &columns, &parent, "rel");
        assert_eq!(indexes[0].id, "fixture.users.users_pkey#i");
        assert_eq!(constraints[0].id, "fixture.users.users_pkey#c");
        assert_ne!(indexes[0].id, constraints[0].id);
    }

    #[test]
    fn parse_columns_builds_ids() {
        let columns = cols(&["name", "ns"]);
        let rows = vec![
            row(&["id", "public.users"]),
            row(&["email", "public.users"]),
        ];
        let parent = make_node(
            "public.users".into(),
            Some("public".into()),
            NodeKind::Table,
            "users".into(),
            true,
        );
        let nodes = parse_columns(&rows, &columns, &parent);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id, "public.users.id");
        assert_eq!(nodes[0].kind, NodeKind::Column);
        assert_eq!(nodes[0].parent.as_deref(), Some("public.users"));
        assert!(!nodes[0].has_children);
    }

    #[test]
    fn sort_nodes_orders_by_id_then_label() {
        let mut nodes = vec![
            make_node("b".into(), None, NodeKind::Table, "b".into(), false),
            make_node("a".into(), None, NodeKind::Table, "a".into(), false),
        ];
        sort_nodes(&mut nodes);
        assert_eq!(nodes[0].id, "a");
        assert_eq!(nodes[1].id, "b");
    }

    #[test]
    fn constraints_are_grouped_by_heading() {
        let columns = cols(&["name", "typ", "def"]);
        let rows = vec![
            row(&["passes_pkey", "p", "PRIMARY KEY (id)"]),
            row(&[
                "passes_owner_fkey",
                "f",
                "FOREIGN KEY (owner) REFERENCES users(id)",
            ]),
            row(&["passes_status_check", "c", "CHECK (status <> '')"]),
        ];
        let mut out = String::new();
        append_constraints(&mut out, &rows, &columns);
        assert!(out.starts_with("Constraints:\n"));
        assert!(out.contains("  PRIMARY KEY (id)\n"));
        assert!(out.contains("  CHECK (status <> '')\n"));
        let fk_at = out.find("Foreign-key constraints:").expect("fk heading");
        assert!(fk_at > out.find("Constraints:").expect("constraints heading"));
    }

    #[test]
    fn parent_id_schema_splits() {
        assert_eq!(parent_id_schema("public.users.id"), "public");
        assert_eq!(parent_id_schema("public"), "public");
    }

    #[test]
    fn relation_columns_are_aligned_and_complete() {
        let rows = vec![
            [
                "id".to_owned(),
                "integer".to_owned(),
                "not null".to_owned(),
                "nextval('users_id_seq'::regclass)".to_owned(),
            ],
            [
                "user_id".to_owned(),
                "integer".to_owned(),
                "not null".to_owned(),
                String::new(),
            ],
        ];
        let text = format_relation_columns(&rows);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "Columns:");
        assert!(lines.contains(&"  id"), "{text}");
        assert!(lines.contains(&"  user_id"), "{text}");
        assert!(
            lines
                .iter()
                .any(|line| line.trim_start().starts_with("type:    integer"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.trim_start().starts_with("null:    not null"))
        );
        assert!(text.contains("default: nextval('users_id_seq'::regclass)"));
        assert!(!text.contains("Column  Type"), "{text}");
    }

    #[test]
    fn long_defaults_wrap_with_continuation_indent() {
        let long = concat!(
            "nextval('\"messages-manage-service\".migrations_id_seq'::regclass) ",
            "nextval('\"messages-manage-service\".migrations_id_seq'::regclass)"
        );
        let rows = vec![[
            "id".to_owned(),
            "integer".to_owned(),
            "not null".to_owned(),
            long.to_owned(),
        ]];
        let text = format_relation_columns(&rows);
        assert!(text.lines().count() > 5, "{text}");
        assert!(text.lines().any(|line| line.starts_with("             ")));
    }
}
