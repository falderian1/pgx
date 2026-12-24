//! Completion support: a flat snapshot of catalog objects for ranking,
//! plus the built-in SQL keyword list. Populated from `CatalogNode`s the
//! schema browser already loads; refreshed in the background, never on the
//! typing path.

use crate::catalog::{CatalogNode, NodeKind};
use std::collections::HashMap;

/// One completable object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    /// Insert text (label).
    pub label: String,
    /// `schema.table` / `schema.column` id for qualified lookups.
    pub id: String,
    pub kind: CompletionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Schema,
    Table,
    View,
    MatView,
    Column,
    Function,
    Sequence,
    Keyword,
}

impl CompletionKind {
    /// Short popup suffix, psql-ish.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Schema => "schema",
            Self::Table => "table",
            Self::View => "view",
            Self::MatView => "matview",
            Self::Column => "column",
            Self::Function => "function",
            Self::Sequence => "sequence",
            Self::Keyword => "keyword",
        }
    }
}

/// Flat view of the catalog for completion.
#[derive(Debug, Clone, Default)]
pub struct CatalogSnapshot {
    items: Vec<CompletionItem>,
    by_schema: HashMap<String, Vec<CompletionItem>>,
    columns_of: HashMap<String, Vec<CompletionItem>>,
}

impl CatalogSnapshot {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Items whose id starts with `schema.` (tables, views, columns...).
    pub fn schema_items(&self, schema: &str) -> Vec<CompletionItem> {
        self.by_schema.get(schema).cloned().unwrap_or_default()
    }

    /// Columns of a relation id (`schema.table`).
    pub fn columns_of(&self, relation_id: &str) -> Vec<CompletionItem> {
        self.columns_of
            .get(relation_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Resolve a possibly unqualified relation name to a column-map key.
    pub fn resolve_relation(&self, relation: &str) -> String {
        if relation.contains('.') || self.columns_of.contains_key(relation) {
            return relation.to_owned();
        }
        let mut matches = self.items.iter().filter(|item| {
            matches!(
                item.kind,
                CompletionKind::Table | CompletionKind::View | CompletionKind::MatView
            ) && item.label == relation
        });
        if let Some(item) = matches
            .clone()
            .find(|item| item.id.starts_with("public."))
            .or_else(|| matches.next())
        {
            return item.id.clone();
        }
        let suffix = format!(".{relation}");
        self.columns_of
            .keys()
            .find(|key| {
                key.strip_suffix(&suffix)
                    .is_some_and(|schema| !schema.contains('.'))
            })
            .cloned()
            .unwrap_or_else(|| relation.to_owned())
    }

    /// All items (for general completion).
    pub fn items(&self) -> &[CompletionItem] {
        &self.items
    }

    /// Rebuild from catalog nodes. Node ids are `schema.name` or
    /// `schema.table.column`; kinds map straight through.
    pub fn from_nodes(nodes: &[CatalogNode]) -> Self {
        let mut snapshot = Self::default();
        for node in nodes {
            let kind = match node.kind {
                NodeKind::Schema => CompletionKind::Schema,
                NodeKind::Table => CompletionKind::Table,
                NodeKind::View => CompletionKind::View,
                NodeKind::MatView => CompletionKind::MatView,
                NodeKind::Column => CompletionKind::Column,
                NodeKind::Function => CompletionKind::Function,
                NodeKind::Sequence => CompletionKind::Sequence,
                NodeKind::Type => continue,
                NodeKind::Index | NodeKind::Constraint | NodeKind::Trigger => continue,
            };
            let item = CompletionItem {
                label: node.label.clone(),
                id: node.id.clone(),
                kind,
            };
            match node.kind {
                NodeKind::Schema => snapshot.items.push(item),
                NodeKind::Column => {
                    // id is `schema.table.column`; parent is `schema.table`.
                    if let Some(parent) = &node.parent {
                        snapshot
                            .columns_of
                            .entry(parent.clone())
                            .or_default()
                            .push(item.clone());
                    }
                    snapshot.items.push(item);
                }
                NodeKind::Table
                | NodeKind::View
                | NodeKind::MatView
                | NodeKind::Function
                | NodeKind::Sequence => {
                    if let Some((schema, _)) = node.id.split_once('.') {
                        snapshot
                            .by_schema
                            .entry(schema.to_owned())
                            .or_default()
                            .push(item.clone());
                    }
                    snapshot.items.push(item);
                }
                NodeKind::Type | NodeKind::Index | NodeKind::Constraint | NodeKind::Trigger => {}
            }
        }
        snapshot.items.sort_by(|a, b| a.label.cmp(&b.label));
        snapshot
    }
}

/// SQL keywords for completion (v1 subset; not exhaustive).
pub const KEYWORDS: &[&str] = &[
    "ABORT",
    "ABS",
    "ABSENT",
    "ACCESS",
    "ACOS",
    "ACTIVE",
    "ADD",
    "ADMIN",
    "AFTER",
    "ALL",
    "ALLOCATE",
    "ALTER",
    "ALWAYS",
    "ANALYSE",
    "ANALYZE",
    "AND",
    "ANY",
    "ARRAY",
    "ARRAY_AGG",
    "AS",
    "ASC",
    "ASENSITIVE",
    "ASSERTION",
    "ASSIGNMENT",
    "ASYMMETRIC",
    "AT",
    "ATOMIC",
    "ATTACH",
    "ATTACHMENT",
    "AUTHORIZATION",
    "AVG",
    "BACKWARD",
    "BASE64",
    "BEFORE",
    "BEGIN",
    "BETWEEN",
    "BIGINT",
    "BINARY",
    "BIT",
    "BIT_LENGTH",
    "BOM",
    "BOOLEAN",
    "BOTH",
    "BY",
    "CACHE",
    "CALL",
    "CALLED",
    "CAPTURE",
    "CARDINALITY",
    "CASCADE",
    "CASCADED",
    "CASE",
    "CAST",
    "CATALOG",
    "CATALOG_NAME",
    "CHAINS",
    "CHAR",
    "CHAR_LENGTH",
    "CHARACTER",
    "CHARACTER_LENGTH",
    "CHARACTER_SET_CATALOG",
    "CHECK",
    "CHECKPOINT",
    "CLASS",
    "CLOSE",
    "CLUSTER",
    "COALESCE",
    "COBOL",
    "COLLATE",
    "COLLATION",
    "COLLATION_NAME",
    "COLUMN",
    "COLUMNS",
    "COMMENT",
    "COMMIT",
    "COMMITTED",
    "CONCURRENTLY",
    "CONFIGURATION",
    "CONFLICT",
    "CONNECT",
    "CONNECTION",
    "CONSTRAINT",
    "CONTAINS",
    "CONVERT",
    "COPY",
    "CORRESPONDING",
    "COST",
    "CREATE",
    "CROSS",
    "CSV",
    "CUBE",
    "CURRENT",
    "CURRENT_CATALOG",
    "CURRENT_DATE",
    "CURRENT_ROLE",
    "CURRENT_SCHEMA",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURRENT_PATH",
    "CURRENT_USER",
    "CURSOR",
    "CYCLE",
    "DATA",
    "DATABASE",
    "DATETIME",
    "DAY",
    "DEALLOCATE",
    "DEC",
    "DECIMAL",
    "DECLARE",
    "DEFAULT",
    "DEFAULTS",
    "DEFERRABLE",
    "DEFERRED",
    "DEFINE",
    "DELETE",
    "DELIMITER",
    "DELIMITERS",
    "DEPENDS",
    "DESC",
    "DETACH",
    "DIAGNOSTICS",
    "DISCONNECT",
    "DISTINCT",
    "DO",
    "DOUBLE",
    "DROP",
    "ELSE",
    "EMPTY",
    "ENABLE",
    "ENCODING",
    "ENCRYPTED",
    "END",
    "ENUM",
    "ESCAPE",
    "EVENT",
    "EXCEPT",
    "EXCLUDE",
    "EXCLUDING",
    "EXCLUSIVE",
    "EXECUTE",
    "EXISTS",
    "EXPLAIN",
    "EXP",
    "EXTENSION",
    "EXTERNAL",
    "EXTRACT",
    "FALSE",
    "FAMILY",
    "FETCH",
    "FILTER",
    "FIRST",
    "FLOAT",
    "FLOOR",
    "FOLLOWING",
    "FOR",
    "FORCE",
    "FOREIGN",
    "FORWARD",
    "FREEZE",
    "FROM",
    "FULL",
    "FUNCTION",
    "FUSION",
    "GENERATED",
    "GET",
    "GLOBAL",
    "GRANT",
    "GREATEST",
    "GROUP",
    "GROUPING",
    "HANDLER",
    "HAVING",
    "HEADER",
    "HOLD",
    "HOUR",
    "IDENTITY",
    "IF",
    "ILIKE",
    "IMMEDIATE",
    "IMMUTABLE",
    "IMPLEMENTATION",
    "IMPLICIT",
    "IN",
    "INCLUDE",
    "INCLUDING",
    "INCREMENT",
    "INDEX",
    "INDEXES",
    "INHERIT",
    "INITIALLY",
    "INNER",
    "INOUT",
    "INPUT",
    "INSENSITIVE",
    "INSERT",
    "INSTANTIABLE",
    "INT",
    "INTEGER",
    "INTERSECT",
    "INTO",
    "IS",
    "ISNULL",
    "ISOLATION",
    "JOIN",
    "JSON",
    "JSON_ARRAY",
    "JSON_OBJECT",
    "KEY",
    "LAG",
    "LANCOMPILER",
    "LANGUAGE",
    "LARGE",
    "LAST",
    "LATERAL",
    "LEAD",
    "LEADING",
    "LEAKPROOF",
    "LEFT",
    "LENGTH",
    "LEVEL",
    "LIKE",
    "LIMIT",
    "LISTEN",
    "LOAD",
    "LOCAL",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "LOCATION",
    "LOCK",
    "LOCKED",
    "LOGGED",
    "LOWER",
    "MAPPED",
    "MATCH",
    "MATCHED",
    "MATERIALIZED",
    "MAX",
    "MAXVALUE",
    "MEMBER",
    "MERGE",
    "METHOD",
    "MIN",
    "MINUTE",
    "MINVALUE",
    "MODE",
    "MONTH",
    "MORE",
    "MOVE",
    "MSKEY",
    "NAME",
    "NAN",
    "NATIONAL",
    "NATURAL",
    "NAV",
    "NESTED",
    "NEW",
    "NEXT",
    "NO",
    "NONE",
    "NORMALIZE",
    "NOT",
    "NOTHING",
    "NOTIFY",
    "NOTNULL",
    "NOWAIT",
    "NULL",
    "NULLIF",
    "NULLS",
    "NUMBER",
    "NUMERIC",
    "OBJECT",
    "OCCURRENCES_REGEX",
    "OCTETS",
    "OF",
    "OFFSET",
    "OMIT",
    "ON",
    "ONLY",
    "OPERATOR",
    "OPTION",
    "OPTIONS",
    "OR",
    "ORDER",
    "ORDINALITY",
    "OTHERS",
    "OUT",
    "OUTER",
    "OVER",
    "OVERLAPS",
    "OVERRIDING",
    "OWNED",
    "OWNER",
    "PARALLEL",
    "PARAMETER",
    "PARSER",
    "PARTIAL",
    "PARTITION",
    "PASSING",
    "PASSWORD",
    "PATH",
    "PERCENT",
    "PERIOD",
    "PERMISSION",
    "PLACING",
    "PLANS",
    "POLICY",
    "PORTION",
    "POSITION",
    "POSITION_REGEX",
    "POWER",
    "PRECEDES",
    "PRECISION",
    "PREPARE",
    "PREPARED",
    "PRIMARY",
    "PRIOR",
    "PRIVILEGES",
    "PROCEDURAL",
    "PROCEDURE",
    "PROGRAM",
    "PUBLICATION",
    "QUALIFY",
    "QUERY",
    "QUOTE",
    "RANGE",
    "READ",
    "RECHECK",
    "RECURSIVE",
    "REF",
    "REFERENCE",
    "REFERENCES",
    "REFRESH",
    "REINDEX",
    "RELATIVE",
    "RELEASE",
    "RENAME",
    "REPEATABLE",
    "REPLACE",
    "REPLICA",
    "RESET",
    "RESTART",
    "RESTRICT",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "ROLLUP",
    "ROW",
    "ROWS",
    "RUNNING",
    "SAVEPOINT",
    "SCHEMA",
    "SCHEMAS",
    "SCOLLATION",
    "SCOPE",
    "SCROLL",
    "SEARCH",
    "SECOND",
    "SECURITY",
    "SELECT",
    "SEQUENCE",
    "SEQUENCES",
    "SERIALIZABLE",
    "SERVER",
    "SESSION",
    "SET",
    "SETS",
    "SHARE",
    "SHOW",
    "SIMILAR",
    "SIMPLE",
    "SKIP",
    "SNAPSHOT",
    "SOME",
    "SOURCE",
    "SQL",
    "STABLE",
    "START",
    "STATEMENT",
    "STATIC",
    "STATISTICS",
    "STDIN",
    "STDOUT",
    "STORAGE",
    "STORED",
    "STRICT",
    "STRIP",
    "STRUCTURE",
    "STYLE",
    "SUBSCRIPTION",
    "SUBSTRING",
    "SUM",
    "SYMMETRIC",
    "SYSID",
    "SYSTEM",
    "TABLE",
    "TABLES",
    "TABLESAMPLE",
    "TABLESPACE",
    "TEMP",
    "TEMPLATE",
    "TEMPORARY",
    "TEXT",
    "THEN",
    "TIME",
    "TIMESTAMP",
    "TO",
    "TRAILING",
    "TRANSACTION",
    "TRANSFORM",
    "TREAT",
    "TRIGGER",
    "TRIM",
    "TRUE",
    "TRUNCATE",
    "TRUSTED",
    "TYPE",
    "UNBOUNDED",
    "UNCOMMITTED",
    "UNION",
    "UNIQUE",
    "UNKNOWN",
    "UNLISTEN",
    "UNLOGGED",
    "UNTIL",
    "UPDATE",
    "USER",
    "USING",
    "UUID",
    "VACUUM",
    "VALID",
    "VALIDATE",
    "VALIDATOR",
    "VALUE",
    "VALUES",
    "VARCHAR",
    "VARIADIC",
    "VARYING",
    "VERSION",
    "VIEW",
    "VIEWS",
    "VOLATILE",
    "WHEN",
    "WHERE",
    "WIDTH_BUCKET",
    "WINDOW",
    "WITH",
    "WITHIN",
    "WITHOUT",
    "WORK",
    "WRAPPER",
    "WRITE",
    "XML",
    "YEAR",
    "YES",
    "ZONE",
];

/// Keyword items for the snapshot.
pub fn keyword_items() -> Vec<CompletionItem> {
    KEYWORDS
        .iter()
        .map(|keyword| CompletionItem {
            label: (*keyword).to_owned(),
            id: (*keyword).to_owned(),
            kind: CompletionKind::Keyword,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{NodeKind, make_node};

    #[test]
    fn snapshot_indexes_by_schema_and_columns() {
        let nodes = vec![
            make_node(
                "public".into(),
                None,
                NodeKind::Schema,
                "public".into(),
                true,
            ),
            make_node(
                "public.users".into(),
                Some("public".into()),
                NodeKind::Table,
                "users".into(),
                true,
            ),
            make_node(
                "public.users.id".into(),
                Some("public.users".into()),
                NodeKind::Column,
                "id".into(),
                false,
            ),
            make_node(
                "pg_catalog.pg_class".into(),
                Some("pg_catalog".into()),
                NodeKind::Index,
                "pg_class".into(),
                false,
            ),
        ];
        let snapshot = CatalogSnapshot::from_nodes(&nodes);
        assert_eq!(snapshot.len(), 3); // index kind skipped
        assert_eq!(snapshot.schema_items("public").len(), 1); // users only
        assert!(snapshot.schema_items("pg_catalog").is_empty());
        assert_eq!(snapshot.columns_of("public.users").len(), 1);
        assert!(snapshot.columns_of("nope").is_empty());
        assert_eq!(snapshot.resolve_relation("public.users"), "public.users");
        assert_eq!(snapshot.resolve_relation("users"), "public.users");
        assert_eq!(snapshot.resolve_relation("nope"), "nope");
    }

    #[test]
    fn keywords_present() {
        let items = keyword_items();
        assert!(items.iter().any(|item| item.label == "SELECT"));
        assert!(
            items
                .iter()
                .all(|item| item.kind == CompletionKind::Keyword)
        );
    }
}
