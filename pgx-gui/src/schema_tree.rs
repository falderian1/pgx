//! Visible schema-tree rows from lazy-loaded catalog nodes.

use pgx_db::catalog::CatalogNode;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct TreeRow {
    pub node: CatalogNode,
    pub depth: usize,
    pub expanded: bool,
}

pub fn visible_rows(
    schemas: &[CatalogNode],
    children: &HashMap<String, Vec<CatalogNode>>,
    expanded: &HashSet<String>,
    filter: &str,
) -> Vec<TreeRow> {
    let needle = filter.trim().to_lowercase();
    let mut cache: HashMap<String, bool> = HashMap::new();
    for node in schemas {
        matches_cached(node, children, &needle, &mut cache);
    }
    let mut rows = Vec::new();
    for node in schemas {
        if cache.get(&node.id).copied().unwrap_or(false) {
            collect(node, 0, &needle, children, expanded, &cache, &mut rows);
        }
    }
    rows
}

fn collect(
    node: &CatalogNode,
    depth: usize,
    needle: &str,
    children: &HashMap<String, Vec<CatalogNode>>,
    expanded: &HashSet<String>,
    cache: &HashMap<String, bool>,
    rows: &mut Vec<TreeRow>,
) {
    let has_matching_children = !needle.is_empty()
        && children.get(&node.id).is_some_and(|list| {
            list.iter()
                .any(|child| cache.get(&child.id).copied().unwrap_or(false))
        });
    let is_expanded = expanded.contains(&node.id) || has_matching_children;
    rows.push(TreeRow {
        node: node.clone(),
        depth,
        expanded: is_expanded,
    });
    if !is_expanded {
        return;
    }
    if let Some(kids) = children.get(&node.id) {
        for child in kids {
            if needle.is_empty() || cache.get(&child.id).copied().unwrap_or(false) {
                collect(child, depth + 1, needle, children, expanded, cache, rows);
            }
        }
    }
}

fn matches_cached(
    node: &CatalogNode,
    children: &HashMap<String, Vec<CatalogNode>>,
    needle: &str,
    cache: &mut HashMap<String, bool>,
) -> bool {
    if let Some(&known) = cache.get(&node.id) {
        return known;
    }
    let mut matched = needle.is_empty() || node.label.to_lowercase().contains(needle);
    if !matched && let Some(list) = children.get(&node.id) {
        for child in list {
            if matches_cached(child, children, needle, cache) {
                matched = true;
                break;
            }
        }
    }
    cache.insert(node.id.clone(), matched);
    matched
}

#[cfg(test)]
mod tests {
    use super::visible_rows;
    use pgx_db::catalog::{CatalogNode, NodeKind};
    use std::collections::{HashMap, HashSet};

    fn node(id: &str, label: &str, kind: NodeKind, has_children: bool) -> CatalogNode {
        CatalogNode {
            id: id.into(),
            parent: None,
            kind,
            label: label.into(),
            has_children,
        }
    }

    #[test]
    fn expanded_children_and_filter_are_visible() {
        let schema = node("public", "public", NodeKind::Schema, true);
        let table = node("public.users", "users", NodeKind::Table, true);
        let mut children = HashMap::new();
        children.insert("public".to_owned(), vec![table]);
        let rows = visible_rows(
            std::slice::from_ref(&schema),
            &children,
            &HashSet::from(["public".to_owned()]),
            "",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].depth, 1);
        let filtered = visible_rows(
            std::slice::from_ref(&schema),
            &children,
            &HashSet::new(),
            "users",
        );
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].node.id, "public");
    }

    #[test]
    fn filtering_hides_siblings_without_match() {
        let schema = node("public", "public", NodeKind::Schema, true);
        let users = node("public.users", "users", NodeKind::Table, false);
        let orders = node("public.orders", "orders", NodeKind::Table, false);
        let mut children = HashMap::new();
        children.insert("public".to_owned(), vec![users, orders]);
        let filtered = visible_rows(
            std::slice::from_ref(&schema),
            &children,
            &HashSet::new(),
            "users",
        );
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[1].node.id, "public.users");
    }
}
