use crate::theme::Theme;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

/// A single node in the in-memory schema forest. Pure UI data: never fetched here.
#[derive(Debug, Clone)]
pub struct TreeNode {
    pub id: String,
    pub label: String,
    pub leaf: bool,
    pub expanded: bool,
    pub children: Vec<TreeNode>,
}

/// Stateful widget state for the schema tree. Holds an already-fetched forest.
#[derive(Debug, Clone, Default)]
pub struct TreeState {
    pub roots: Vec<TreeNode>,
    pub selected: String,
    pub filter: String,
    pub top: usize,
    /// Horizontal scroll offset in display cells for long labels.
    pub left: usize,
    /// Keep the viewport where the wheel put it instead of following selection.
    pub manual_scroll: bool,
}

impl TreeState {
    pub fn set_roots(&mut self, roots: Vec<TreeNode>) {
        self.roots = roots;
        self.top = 0;
        self.left = 0;
    }

    /// Width in cells of the widest visible tree row.
    pub fn content_width(&self) -> usize {
        if self.filter.is_empty() {
            return max_width_nodes(&self.roots, 0);
        }
        let mut max = 0;
        for (id, depth) in self.visible() {
            let node = find_ref(&self.roots, &id);
            let (marker, label) = match node {
                Some(node) => (disclosure(node), node.label.as_str()),
                None => ("  ", id.as_str()),
            };
            let width = depth * 2
                + unicode_width::UnicodeWidthStr::width(marker)
                + unicode_width::UnicodeWidthStr::width(label);
            max = max.max(width);
        }
        max
    }

    /// Scroll horizontally, clamped so content cannot be scrolled past its end.
    pub fn scroll_horizontal(&mut self, delta: i16, view_width: usize) {
        let max = self.content_width().saturating_sub(view_width);
        let next = self.left as i32 + i32::from(delta);
        self.left = next.clamp(0, max as i32) as usize;
    }

    pub fn clamp_horizontal(&mut self, view_width: usize) {
        let max = self.content_width().saturating_sub(view_width);
        self.left = self.left.min(max);
    }

    /// Depth-first walk of expanded nodes, returning `(id, depth)` in display order.
    /// Respects `expanded` flags. Pure, ignores the filter.
    pub fn flatten(&self) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        for root in &self.roots {
            flatten_node(root, 0, &mut out);
        }
        out
    }

    /// Like `flatten`, but when `filter` is non-empty keeps only nodes whose label
    /// fuzzy-matches the filter (nucleo, case-insensitive) plus their ancestors,
    /// auto-expanding along matched paths. Pure.
    pub fn visible(&self) -> Vec<(String, usize)> {
        if self.filter.is_empty() {
            return self.flatten();
        }
        let mut out = Vec::new();
        for root in &self.roots {
            visible_node(root, 0, &self.filter, &mut out);
        }
        out
    }

    /// Move selection down through visible rows.
    pub fn move_down(&mut self) {
        let rows = self.visible();
        if rows.is_empty() {
            return;
        }
        let index = position_of(&rows, &self.selected);
        let next = index.map_or(0, |i| (i + 1).min(rows.len() - 1));
        self.selected = rows[next].0.clone();
    }

    /// Move selection up through visible rows.
    pub fn move_up(&mut self) {
        let rows = self.visible();
        if rows.is_empty() {
            return;
        }
        let index = position_of(&rows, &self.selected);
        let next = index.map_or(0, |i| i.saturating_sub(1));
        self.selected = rows[next].0.clone();
    }

    /// Expand/collapse the selected node.
    pub fn toggle(&mut self) {
        let id = self.selected.clone();
        if let Some(node) = self.find_mut(&id) {
            node.expanded = !node.expanded;
        }
    }

    /// Keep selection within the visible window and `top` within range.
    pub fn clamp(&mut self, height: usize) {
        let rows = self.visible();
        if rows.is_empty() {
            self.top = 0;
            return;
        }
        let visible = height.saturating_sub(2).max(1);
        if !self.manual_scroll {
            let selected_index = position_of(&rows, &self.selected).unwrap_or(0);
            if selected_index < self.top {
                self.top = selected_index;
            }
            if selected_index >= self.top + visible {
                self.top = selected_index - visible + 1;
            }
        }
        self.top = self.top.min(rows.len().saturating_sub(visible));
    }

    /// Scroll the visible tree window without moving the selected node.
    pub fn scroll_view(&mut self, height: usize, delta: i16) {
        let len = self.visible().len();
        let visible = height.saturating_sub(2).max(1);
        let max_top = len.saturating_sub(visible);
        let next = (self.top as i32 + i32::from(delta)).clamp(0, max_top as i32);
        self.top = next as usize;
        self.manual_scroll = true;
    }

    /// Recursively find a node mutably by id.
    pub fn find_mut(&mut self, id: &str) -> Option<&mut TreeNode> {
        for root in &mut self.roots {
            if let Some(found) = find_mut_node(root, id) {
                return Some(found);
            }
        }
        None
    }

    /// For a table-like node id `"schema.table"`, return a sample SELECT.
    /// Quotes identifiers by splitting on `.` and doubling embedded quotes.
    pub fn insert_select_sql(&self, node_id: &str) -> Option<String> {
        let (schema, table) = node_id.split_once('.')?;
        Some(format!(
            "SELECT * FROM \"{}\".\"{}\" LIMIT 100;",
            quote_ident(schema),
            quote_ident(table)
        ))
    }
}

fn quote_ident(value: &str) -> String {
    value.replace('"', "\"\"")
}

fn position_of(rows: &[(String, usize)], id: &str) -> Option<usize> {
    rows.iter().position(|(row_id, _)| row_id == id)
}

fn flatten_node(node: &TreeNode, depth: usize, out: &mut Vec<(String, usize)>) {
    out.push((node.id.clone(), depth));
    if node.expanded {
        for child in &node.children {
            flatten_node(child, depth + 1, out);
        }
    }
}

thread_local! {
    static MATCHER: std::cell::RefCell<Matcher> =
        std::cell::RefCell::new(Matcher::new(Config::DEFAULT));
}

/// True when `label` fuzzy-matches `needle` (nucleo, case-insensitive).
fn fuzzy_match(label: &str, needle: &str) -> bool {
    let mut haystack = Vec::new();
    let mut pattern = Vec::new();
    // Lowercase both sides: nucleo 0.3.1 asserts on mixed-case ASCII
    // needles, and the filter is documented as case-insensitive.
    let label_lower = label.to_lowercase();
    let needle_lower = needle.to_lowercase();
    let haystack = Utf32Str::new(&label_lower, &mut haystack);
    let pattern = Utf32Str::new(&needle_lower, &mut pattern);
    MATCHER.with(|matcher| {
        matcher
            .borrow_mut()
            .fuzzy_match(haystack, pattern)
            .is_some()
    })
}

/// Append `node` if it (or a descendant) matches `needle`, recursing into children
/// so ancestors of matches stay reachable.
fn visible_node(node: &TreeNode, depth: usize, needle: &str, out: &mut Vec<(String, usize)>) {
    let self_match = fuzzy_match(&node.label, needle);
    let mut child_rows = Vec::new();
    for child in &node.children {
        visible_node(child, depth + 1, needle, &mut child_rows);
    }
    if self_match || !child_rows.is_empty() {
        out.push((node.id.clone(), depth));
        out.extend(child_rows);
    }
}

fn find_mut_node<'a>(node: &'a mut TreeNode, id: &str) -> Option<&'a mut TreeNode> {
    if node.id == id {
        return Some(node);
    }
    for child in &mut node.children {
        if let Some(found) = find_mut_node(child, id) {
            return Some(found);
        }
    }
    None
}

pub fn render(frame: &mut Frame<'_>, area: Rect, state: &TreeState, theme: &Theme, focused: bool) {
    let border = if focused {
        theme.accent()
    } else {
        theme.border()
    };
    let title = if state.filter.is_empty() {
        if state.left > 0 {
            format!("schema · col {}", state.left + 1)
        } else {
            "schema".to_owned()
        }
    } else {
        format!("schema /{}", state.filter)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()).bg(theme.sidebar()));
    frame.render_widget(block, area);
    let inner = inner_area(area);

    let rows = state.visible();
    let content_w = state.content_width();
    let visible = inner.height as usize;
    let mut lines = Vec::with_capacity(visible);
    for offset in 0..visible {
        let index = state.top + offset;
        let Some((id, depth)) = rows.get(index) else {
            break;
        };
        let node = find_ref(&state.roots, id);
        let (marker, label) = match node {
            Some(node) => (disclosure(node), node.label.as_str()),
            None => ("  ", id.as_str()),
        };
        let selected = id == &state.selected;
        lines.push(build_line(
            depth, marker, label, selected, state.left, theme,
        ));
    }
    frame.render_widget(Paragraph::new(lines), inner);
    crate::scroll::render_horizontal(
        frame,
        area,
        state.left,
        usize::from(inner.width),
        content_w,
        theme,
    );
}

fn max_width_nodes(nodes: &[TreeNode], depth: usize) -> usize {
    let mut max = 0;
    for node in nodes {
        let width = depth * 2
            + unicode_width::UnicodeWidthStr::width(disclosure(node))
            + unicode_width::UnicodeWidthStr::width(node.label.as_str());
        max = max.max(width);
        if node.expanded {
            max = max.max(max_width_nodes(&node.children, depth + 1));
        }
    }
    max
}

fn disclosure(node: &TreeNode) -> &'static str {
    if node.leaf {
        "  "
    } else if node.expanded {
        "▾ "
    } else {
        "▸ "
    }
}

fn build_line(
    depth: &usize,
    marker: &str,
    label: &str,
    selected: bool,
    left: usize,
    theme: &Theme,
) -> Line<'static> {
    let indent = "  ".repeat(*depth);
    let text = trim_left(&format!("{indent}{marker}{label}"), left);
    let style = if selected {
        Style::new()
            .bg(theme.accent())
            .fg(theme.on_accent())
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(theme.foreground()).bg(theme.sidebar())
    };
    Line::from(Span::styled(text, style))
}

fn trim_left(text: &str, skip: usize) -> String {
    if skip == 0 {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let width = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used < skip {
            used += width;
            continue;
        }
        out.push(ch);
    }
    out
}

fn find_ref<'a>(nodes: &'a [TreeNode], id: &str) -> Option<&'a TreeNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(found) = find_ref(&node.children, id) {
            return Some(found);
        }
    }
    None
}

fn inner_area(area: Rect) -> Rect {
    Block::default().borders(Borders::ALL).inner(area)
}

#[cfg(test)]
mod tests {
    use super::{TreeNode, TreeState, render};
    use crate::{testing::render_to_string, theme::Theme};
    use std::time::{Duration, Instant};

    fn leaf(id: &str, label: &str) -> TreeNode {
        TreeNode {
            id: id.into(),
            label: label.into(),
            leaf: true,
            expanded: false,
            children: Vec::new(),
        }
    }

    fn branch(id: &str, label: &str, expanded: bool, children: Vec<TreeNode>) -> TreeNode {
        TreeNode {
            id: id.into(),
            label: label.into(),
            leaf: false,
            expanded,
            children,
        }
    }

    fn sample() -> Vec<TreeNode> {
        vec![
            branch(
                "public",
                "public",
                true,
                vec![
                    branch(
                        "public.users",
                        "users",
                        true,
                        vec![
                            leaf("public.users.id", "id"),
                            leaf("public.users.email", "email"),
                        ],
                    ),
                    leaf("public.orders", "orders"),
                ],
            ),
            branch(
                "auth",
                "auth",
                false,
                vec![leaf("auth.sessions", "sessions")],
            ),
        ]
    }

    #[test]
    fn empty_snapshot() {
        let state = TreeState::default();
        let rendered = render_to_string(40, 8, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), false);
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn expanded_snapshot() {
        let mut state = TreeState::default();
        state.set_roots(sample());
        state.selected = "public.users.email".into();
        let rendered = render_to_string(40, 10, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), false);
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn filtered_snapshot() {
        let mut state = TreeState::default();
        state.set_roots(sample());
        state.filter = "sessions".into();
        state.selected = "auth.sessions".into();
        let rendered = render_to_string(40, 10, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), false);
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn horizontal_scroll_trims_long_labels_and_shows_bar() {
        let mut state = TreeState::default();
        state.set_roots(vec![leaf(
            "public.a_very_long_table_name_that_never_fits",
            "a_very_long_table_name_that_never_fits",
        )]);
        let before = render_to_string(20, 5, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), true);
        });
        assert!(before.contains('◀'), "{before}");
        assert!(before.contains("▶"), "{before}");
        assert!(state.content_width() > 16);
        state.scroll_horizontal(4, 16);
        assert_eq!(state.left, 4);
        let after = render_to_string(20, 5, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), true);
        });
        assert!(after.contains("col 5"), "{after}");
        assert_ne!(before, after);
        state.scroll_horizontal(-100, 16);
        assert_eq!(state.left, 0);
        state.scroll_horizontal(1000, 16);
        assert_eq!(state.left, state.content_width() - 16);
    }

    #[test]
    fn flatten_respects_expanded() {
        let mut state = TreeState::default();
        state.set_roots(sample());
        let rows = state.flatten();
        let ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "public",
                "public.users",
                "public.users.id",
                "public.users.email",
                "public.orders",
                "auth",
            ]
        );
        let depths: Vec<usize> = rows.iter().map(|(_, d)| *d).collect();
        assert_eq!(depths, vec![0, 1, 2, 2, 1, 0]);
    }

    #[test]
    fn visible_keeps_ancestors_of_matches() {
        let mut state = TreeState::default();
        state.set_roots(sample());
        state.filter = "SESSIONS".into();
        let rows = state.visible();
        let ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["auth", "auth.sessions"]);
    }

    #[test]
    fn fuzzy_filter_matches_subsequences() {
        let mut state = TreeState::default();
        state.set_roots(sample());
        state.filter = "usrs".into();
        let ids: Vec<String> = state.visible().into_iter().map(|(id, _)| id).collect();
        assert!(ids.contains(&"public.users".to_string()));
        assert!(ids.contains(&"public".to_string()));
        assert!(!ids.contains(&"public.orders".to_string()));
    }

    #[test]
    fn filters_ten_thousand_nodes_fast() {
        let big = branch(
            "root",
            "root",
            true,
            (0..10_000)
                .map(|i| leaf(&format!("root.n{i}"), &format!("node-{i}")))
                .collect(),
        );
        let mut state = TreeState::default();
        state.set_roots(vec![big]);
        state.filter = "nd999".into();
        let started = Instant::now();
        let rows = state.visible();
        let elapsed = started.elapsed();
        assert!(rows.iter().any(|(id, _)| id == "root.n999"));
        assert!(rows.iter().any(|(id, _)| id == "root"));
        assert!(
            elapsed < Duration::from_millis(500),
            "filter took {elapsed:?}"
        );
    }

    #[test]
    fn insert_select_sql_quotes_identifiers() {
        let state = TreeState::default();
        assert_eq!(
            state.insert_select_sql("public.users"),
            Some("SELECT * FROM \"public\".\"users\" LIMIT 100;".into())
        );
        assert_eq!(
            state.insert_select_sql("weird\"schema.ta\"ble"),
            Some("SELECT * FROM \"weird\"\"schema\".\"ta\"\"ble\" LIMIT 100;".into())
        );
        assert_eq!(state.insert_select_sql("nodot"), None);
    }

    #[test]
    fn move_and_toggle_update_selection() {
        let mut state = TreeState::default();
        state.set_roots(sample());
        state.selected = "public".into();
        state.move_down();
        assert_eq!(state.selected, "public.users");
        state.move_up();
        assert_eq!(state.selected, "public");
        state.toggle();
        assert!(!state.find_mut("public").map(|n| n.expanded).unwrap_or(true));
    }

    #[test]
    fn lazy_branch_nodes_show_disclosure_marker() {
        let mut state = TreeState::default();
        state.set_roots(vec![branch("auth", "auth", false, Vec::new())]);
        let collapsed = render_to_string(40, 4, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), false);
        });
        assert!(collapsed.contains("▸ auth"), "rendered:\n{collapsed}");
        state.find_mut("auth").expect("node").expanded = true;
        let expanded = render_to_string(40, 4, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), false);
        });
        assert!(expanded.contains("▾ auth"), "rendered:\n{expanded}");
    }

    #[test]
    fn renders_ten_thousand_nodes_fast_and_bounded() {
        let big = branch(
            "root",
            "root",
            true,
            (0..10_000)
                .map(|i| leaf(&format!("root.n{i}"), &format!("node-{i}")))
                .collect(),
        );
        let mut state = TreeState::default();
        state.set_roots(vec![big]);
        state.top = 5_000;
        state.selected = "root.n5000".into();

        let started = Instant::now();
        let rendered = render_to_string(80, 24, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), false);
        });
        let elapsed = started.elapsed();
        assert!(rendered.lines().count() <= 25);
        assert!(
            elapsed < Duration::from_millis(500),
            "render took {elapsed:?}"
        );
    }
}
