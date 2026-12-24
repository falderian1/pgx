//! Schema tab: an interactive ER graph with colour-coded table cards,
//! foreign-key badges, layered auto-layout and clean orthogonal relation lines.

use crate::theme::Theme;
use pgx_db::schema_graph::{GraphColumn, GraphTable, SchemaGraph};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MARGIN: i32 = 1;

#[derive(Debug, Clone, Copy)]
struct LayoutMetrics {
    h_gap: i32,
    v_gap: i32,
    grid_gap_x: i32,
    grid_gap_y: i32,
    component_gap: i32,
}

impl LayoutMetrics {
    fn for_zoom(zoom: i32) -> Self {
        let pos = zoom.max(0);
        let neg = i32::try_from((-i64::from(zoom)).clamp(0, 1_000)).unwrap_or(1_000);
        Self {
            h_gap: 10i32
                .saturating_add(pos.saturating_mul(3))
                .saturating_sub(neg.saturating_mul(2))
                .max(4),
            v_gap: 2i32.saturating_add(pos).saturating_sub(neg).max(1),
            grid_gap_x: 3i32
                .saturating_add(pos.saturating_mul(2))
                .saturating_sub(neg)
                .max(1),
            grid_gap_y: 2i32.saturating_add(pos).saturating_sub(neg).max(1),
            component_gap: 3i32.saturating_add(pos).saturating_sub(neg).max(1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LayoutKey {
    selected: usize,
    filter: String,
    focus_mode: u8,
    zoom: i32,
    compact_layout: bool,
    tables_ptr: usize,
    tables_len: usize,
    edges_ptr: usize,
    edges_len: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SchemaMapState {
    /// Index into `SchemaGraph::tables`.
    pub selected: usize,
    pub filter: String,
    pub filtering: bool,
    pub offset_x: i32,
    pub offset_y: i32,
    /// Signed zoom level: 0 = standard, positive grows cards/spacing and
    /// detail without a cap, negative compacts toward keys-only cards.
    pub zoom: i32,
    /// 0 = all tables, 1 = selected + directly connected, 2 = selected schema.
    pub focus_mode: u8,
    pub show_edge_labels: bool,
    pub compact_layout: bool,
    layout_cache: RefCell<Option<(LayoutKey, Rc<GraphLayout>)>>,
}

impl SchemaMapState {
    fn layout_key(&self, graph: &SchemaGraph) -> LayoutKey {
        LayoutKey {
            selected: self.selected,
            filter: self.filter.clone(),
            focus_mode: self.focus_mode,
            zoom: self.zoom,
            compact_layout: self.compact_layout,
            tables_ptr: graph.tables.as_ptr() as usize,
            tables_len: graph.tables.len(),
            edges_ptr: graph.edges.as_ptr() as usize,
            edges_len: graph.edges.len(),
        }
    }

    fn cached_layout(&self, graph: &SchemaGraph) -> Rc<GraphLayout> {
        let key = self.layout_key(graph);
        if let Some((cached_key, layout)) = self.layout_cache.borrow().as_ref()
            && *cached_key == key
        {
            return Rc::clone(layout);
        }
        let layout = Rc::new(compute_layout(self, graph));
        *self.layout_cache.borrow_mut() = Some((key, Rc::clone(&layout)));
        layout
    }

    pub fn clamp(&mut self, tables: usize) {
        if tables == 0 {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(tables - 1);
        }
    }

    pub fn focus_mode_label(&self) -> &'static str {
        match self.focus_mode {
            1 => "connected",
            2 => "schema",
            _ => "all",
        }
    }

    pub fn cycle_focus_mode(&mut self) {
        self.focus_mode = (self.focus_mode + 1) % 3;
    }

    pub fn filtered_indices(&self, graph: &SchemaGraph) -> Vec<usize> {
        let mut indices: Vec<usize> = match self.focus_mode {
            1 => {
                let Some(selected) = graph.tables.get(self.selected) else {
                    return Vec::new();
                };
                let mut included = HashSet::new();
                included.insert(self.selected);
                for edge in &graph.edges {
                    if edge.from_schema == selected.schema
                        && edge.from_table == selected.name
                        && let Some(index) = graph
                            .tables
                            .iter()
                            .position(|t| t.schema == edge.to_schema && t.name == edge.to_table)
                    {
                        included.insert(index);
                    }
                    if edge.to_schema == selected.schema
                        && edge.to_table == selected.name
                        && let Some(index) = graph
                            .tables
                            .iter()
                            .position(|t| t.schema == edge.from_schema && t.name == edge.from_table)
                    {
                        included.insert(index);
                    }
                }
                included.into_iter().collect()
            }
            2 => {
                let Some(selected) = graph.tables.get(self.selected) else {
                    return Vec::new();
                };
                graph
                    .tables
                    .iter()
                    .enumerate()
                    .filter(|(_, table)| table.schema == selected.schema)
                    .map(|(index, _)| index)
                    .collect()
            }
            _ => (0..graph.tables.len()).collect(),
        };
        indices.sort_unstable();
        let needle = self.filter.trim().to_lowercase();
        if needle.is_empty() {
            return indices;
        }
        indices
            .into_iter()
            .filter(|&index| table_matches(&graph.tables[index], &needle))
            .collect()
    }

    /// Keep selection on a visible table after filtering changes.
    pub fn normalize_selection(&mut self, graph: &SchemaGraph) {
        let indices = self.filtered_indices(graph);
        if indices.is_empty() {
            self.selected = 0;
        } else if !indices.contains(&self.selected) {
            self.selected = indices[0];
        }
    }

    pub fn select_next(&mut self, forward: bool, graph: &SchemaGraph) {
        let indices = self.filtered_indices(graph);
        if indices.is_empty() {
            return;
        }
        let position = indices
            .iter()
            .position(|index| *index == self.selected)
            .unwrap_or(0);
        let next = if forward {
            (position + 1) % indices.len()
        } else {
            (position + indices.len() - 1) % indices.len()
        };
        self.selected = indices[next];
    }

    pub fn select_edge(&mut self, end: bool, graph: &SchemaGraph) {
        let indices = self.filtered_indices(graph);
        if let Some(index) = if end { indices.last() } else { indices.first() } {
            self.selected = *index;
        }
    }

    pub fn zoom_in(&mut self) {
        self.zoom = self.zoom.saturating_add(1);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = self.zoom.saturating_sub(1);
    }
}

fn table_matches(table: &GraphTable, needle: &str) -> bool {
    let name = format!("{}.{}", table.schema, table.name).to_lowercase();
    if name.contains(needle) {
        return true;
    }
    table.columns.iter().any(|column| {
        column.name.to_lowercase().contains(needle)
            || column.data_type.to_lowercase().contains(needle)
    })
}

fn display_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

fn truncate_display(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if display_width(text) <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w >= width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn pad_display(text: &str, width: usize) -> String {
    let text = truncate_display(text, width);
    let used = display_width(text.as_str());
    format!("{text}{}", " ".repeat(width.saturating_sub(used)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Badge {
    None,
    Pk,
    Fk,
}

#[derive(Debug, Clone)]
enum CardRow {
    Column {
        badge: Badge,
        name: String,
        data_type: String,
    },
    Note(String),
}

#[derive(Debug, Clone)]
struct CardModel {
    table: usize,
    title: String,
    subtitle: String,
    schema_color_index: usize,
    rows: Vec<CardRow>,
    column_rows: Vec<(String, i32)>,
    width: i32,
    height: i32,
    content_width: i32,
    name_w: usize,
    x: i32,
    y: i32,
}

#[derive(Debug)]
struct DrawEdge {
    parent: usize,
    child: usize,
    edge: usize,
}

#[derive(Debug)]
struct GraphLayout {
    cards: Vec<CardModel>,
    slot_of_table: Vec<Option<usize>>,
    edges: Vec<DrawEdge>,
    bounds_w: i32,
    bounds_h: i32,
}

struct ComponentBlock {
    placements: Vec<(usize, i32, i32)>,
    width: i32,
    height: i32,
    count: usize,
}

fn build_card(
    table_idx: usize,
    table: &GraphTable,
    fk_cols: &HashSet<&str>,
    ref_cols: &HashSet<&str>,
    zoom: i32,
    multi_schema: bool,
    schema_color_index: usize,
) -> CardModel {
    let title = if multi_schema {
        format!("{}.{}", table.schema, table.name)
    } else {
        table.name.clone()
    };
    let subtitle = format!("{} cols", table.columns.len());
    let (keys_only, max_rows, width_cap, min_content) = if zoom < 0 {
        let step = i32::try_from((-i64::from(zoom)).min(1_000)).unwrap_or(1_000);
        let width_cap = 36i32.saturating_sub(step.saturating_mul(4)).max(18);
        let min_content = 14i32.saturating_sub(step).max(8);
        let max_rows = 8i32.saturating_sub(step).max(2) as usize;
        (true, max_rows, width_cap, min_content)
    } else {
        let width_cap = 48i32.saturating_add(zoom.saturating_mul(8));
        let min_content = 20i32.saturating_add(zoom.saturating_mul(4));
        let max_rows = 14usize.saturating_add((zoom as usize).saturating_mul(8));
        (false, max_rows, width_cap, min_content)
    };
    let is_key = |column: &GraphColumn| {
        column.pk
            || fk_cols.contains(column.name.as_str())
            || ref_cols.contains(column.name.as_str())
    };
    let key_indices: Vec<usize> = table
        .columns
        .iter()
        .enumerate()
        .filter(|(_, column)| is_key(column))
        .map(|(index, _)| index)
        .collect();

    let chosen: Vec<usize> = if keys_only {
        if key_indices.is_empty() {
            (0..table.columns.len().min(4)).collect()
        } else {
            key_indices.iter().copied().take(max_rows).collect()
        }
    } else if table.columns.len() <= max_rows {
        (0..table.columns.len()).collect()
    } else {
        let mut picked = Vec::new();
        let mut seen = HashSet::new();
        for &index in &key_indices {
            if picked.len() < max_rows && seen.insert(index) {
                picked.push(index);
            }
        }
        for index in 0..table.columns.len() {
            if picked.len() >= max_rows {
                break;
            }
            if seen.insert(index) {
                picked.push(index);
            }
        }
        picked.sort_unstable();
        picked
    };

    let mut rows = Vec::new();
    let mut column_rows = Vec::new();
    for (row_pos, &col_idx) in chosen.iter().enumerate() {
        let column = &table.columns[col_idx];
        let badge = if column.pk {
            Badge::Pk
        } else if fk_cols.contains(column.name.as_str()) {
            Badge::Fk
        } else {
            Badge::None
        };
        rows.push(CardRow::Column {
            badge,
            name: column.name.clone(),
            data_type: column.data_type.clone(),
        });
        column_rows.push((column.name.clone(), 3 + row_pos as i32));
    }
    if chosen.is_empty() {
        rows.push(CardRow::Note("(no columns)".into()));
    } else if chosen.len() < table.columns.len() {
        rows.push(CardRow::Note(format!(
            "… +{} more",
            table.columns.len() - chosen.len()
        )));
    }

    let content_cap = (width_cap - 4).max(8) as usize;
    let names_max = chosen
        .iter()
        .map(|&i| display_width(&table.columns[i].name))
        .max()
        .unwrap_or(4)
        .max(4);
    let types_max = chosen
        .iter()
        .map(|&i| display_width(&table.columns[i].data_type))
        .max()
        .unwrap_or(4)
        .max(4);
    let budget = content_cap.saturating_sub(4).max(4);
    let name_w = names_max.min(((budget * 3) / 5).max(4));
    let type_w = types_max.min(budget.saturating_sub(name_w));
    let col_width = 4 + name_w + type_w;
    let header_w = display_width(&title) + 1 + display_width(&subtitle);
    let min_content = (min_content as usize).min(content_cap);
    let desired_content = col_width
        .max(header_w.min(content_cap))
        .max(min_content)
        .min(content_cap);
    let width = (desired_content.min((i32::MAX - 4) as usize) as i32) + 4;
    let height = rows.len() as i32 + 4;
    CardModel {
        table: table_idx,
        title,
        subtitle,
        schema_color_index,
        rows,
        column_rows,
        width,
        height,
        content_width: width - 4,
        name_w,
        x: 0,
        y: 0,
    }
}

fn compute_layout(state: &SchemaMapState, graph: &SchemaGraph) -> GraphLayout {
    let indices = state.filtered_indices(graph);
    let mut slot_of_table = vec![None; graph.tables.len()];
    let mut visible_lookup: HashMap<(&str, &str), usize> = HashMap::new();
    for (slot, &table_idx) in indices.iter().enumerate() {
        slot_of_table[table_idx] = Some(slot);
        let table = &graph.tables[table_idx];
        visible_lookup.insert((table.schema.as_str(), table.name.as_str()), slot);
    }

    let mut schemas: Vec<&str> = indices
        .iter()
        .map(|&i| graph.tables[i].schema.as_str())
        .collect();
    schemas.sort_unstable();
    schemas.dedup();
    let multi_schema = schemas.len() > 1;
    let schema_index: HashMap<&str, usize> = schemas
        .iter()
        .enumerate()
        .map(|(i, &schema)| (schema, i))
        .collect();

    let mut fk_cols: Vec<HashSet<&str>> = vec![HashSet::new(); indices.len()];
    let mut ref_cols: Vec<HashSet<&str>> = vec![HashSet::new(); indices.len()];
    let mut edges = Vec::new();
    for (edge_idx, edge) in graph.edges.iter().enumerate() {
        let parent_slot = visible_lookup
            .get(&(edge.to_schema.as_str(), edge.to_table.as_str()))
            .copied();
        let child_slot = visible_lookup
            .get(&(edge.from_schema.as_str(), edge.from_table.as_str()))
            .copied();
        if let (Some(parent), Some(child)) = (parent_slot, child_slot) {
            fk_cols[child].insert(edge.from_column.as_str());
            ref_cols[parent].insert(edge.to_column.as_str());
            edges.push(DrawEdge {
                parent,
                child,
                edge: edge_idx,
            });
        }
    }

    let mut cards = Vec::with_capacity(indices.len());
    for (slot, &table_idx) in indices.iter().enumerate() {
        let table = &graph.tables[table_idx];
        cards.push(build_card(
            table_idx,
            table,
            &fk_cols[slot],
            &ref_cols[slot],
            state.zoom,
            multi_schema,
            schema_index
                .get(table.schema.as_str())
                .copied()
                .unwrap_or(0),
        ));
    }
    let metrics = LayoutMetrics::for_zoom(state.zoom);
    let (bounds_w, bounds_h) = if state.compact_layout {
        pack_compact(&mut cards, &metrics)
    } else {
        pack_layout(&mut cards, &edges, &metrics)
    };
    GraphLayout {
        cards,
        slot_of_table,
        edges,
        bounds_w,
        bounds_h,
    }
}

fn pack_compact(cards: &mut [CardModel], metrics: &LayoutMetrics) -> (i32, i32) {
    if cards.is_empty() {
        return (0, 0);
    }
    let slots: Vec<usize> = (0..cards.len()).collect();
    let block = layout_isolated_grid(&slots, cards, metrics);
    for (slot, x, y) in block.placements {
        cards[slot].x = MARGIN + x;
        cards[slot].y = MARGIN + y;
    }
    (
        MARGIN + block.width + MARGIN,
        MARGIN + block.height + MARGIN,
    )
}

fn pack_layout(cards: &mut [CardModel], edges: &[DrawEdge], metrics: &LayoutMetrics) -> (i32, i32) {
    let n = cards.len();
    if n == 0 {
        return (0, 0);
    }
    let mut adj = vec![Vec::new(); n];
    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    for edge in edges {
        if edge.parent != edge.child && seen.insert((edge.parent, edge.child)) {
            pairs.push((edge.parent, edge.child));
            adj[edge.parent].push(edge.child);
            adj[edge.child].push(edge.parent);
        }
    }

    let mut visited = vec![false; n];
    let mut edge_blocks = Vec::new();
    let mut isolated = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = VecDeque::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(node) = queue.pop_front() {
            comp.push(node);
            for &next in &adj[node] {
                if !visited[next] {
                    visited[next] = true;
                    queue.push_back(next);
                }
            }
        }
        comp.sort_unstable();
        if comp.len() == 1 && adj[comp[0]].is_empty() {
            isolated.push(comp[0]);
        } else {
            edge_blocks.push(layout_component(&comp, &pairs, cards, metrics));
        }
    }

    edge_blocks.sort_by(|a, b| {
        b.count.cmp(&a.count).then_with(|| {
            a.placements
                .first()
                .map(|p| p.0)
                .cmp(&b.placements.first().map(|p| p.0))
        })
    });
    if !isolated.is_empty() {
        isolated.sort_unstable();
        edge_blocks.push(layout_isolated_grid(&isolated, cards, metrics));
    }

    let mut y_cursor = MARGIN;
    let mut max_w = 0;
    for block in &edge_blocks {
        for &(slot, x, y) in &block.placements {
            cards[slot].x = MARGIN + x;
            cards[slot].y = y_cursor + y;
        }
        max_w = max_w.max(block.width);
        y_cursor += block.height + metrics.component_gap;
    }
    let bounds_w = MARGIN + max_w + MARGIN;
    let bounds_h = y_cursor - metrics.component_gap + MARGIN;
    (bounds_w, bounds_h)
}

fn layout_component(
    comp: &[usize],
    pairs: &[(usize, usize)],
    cards: &[CardModel],
    metrics: &LayoutMetrics,
) -> ComponentBlock {
    let members: HashSet<usize> = comp.iter().copied().collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut parents: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(parent, child) in pairs {
        if members.contains(&parent) && members.contains(&child) {
            children.entry(parent).or_default().push(child);
            parents.entry(child).or_default().push(parent);
        }
    }

    let mut indegree: HashMap<usize, usize> = comp
        .iter()
        .map(|&slot| (slot, parents.get(&slot).map_or(0, Vec::len)))
        .collect();
    let mut levels: HashMap<usize, usize> = comp.iter().map(|&slot| (slot, 0)).collect();
    let mut queue: VecDeque<usize> = comp
        .iter()
        .copied()
        .filter(|slot| indegree[slot] == 0)
        .collect();
    let mut processed = HashSet::new();
    while let Some(node) = queue.pop_front() {
        processed.insert(node);
        let level = levels[&node];
        if let Some(kids) = children.get(&node) {
            for &kid in kids {
                let entry = levels.get_mut(&kid).expect("level");
                if *entry < level + 1 {
                    *entry = level + 1;
                }
                let deg = indegree.get_mut(&kid).expect("indegree");
                *deg = deg.saturating_sub(1);
                if *deg == 0 {
                    queue.push_back(kid);
                }
            }
        }
    }
    if processed.len() < comp.len() {
        let leftovers: Vec<usize> = comp
            .iter()
            .copied()
            .filter(|slot| !processed.contains(slot))
            .collect();
        for _ in 0..2 {
            for &node in &leftovers {
                if let Some(ps) = parents.get(&node) {
                    let mut best = levels[&node];
                    for &parent in ps {
                        if processed.contains(&parent) {
                            best = best.max(levels[&parent] + 1);
                        }
                    }
                    levels.insert(node, best);
                }
            }
        }
    }

    let max_level = comp.iter().map(|slot| levels[slot]).max().unwrap_or(0);
    let mut orders: Vec<Vec<usize>> = vec![Vec::new(); max_level + 1];
    for &slot in comp {
        orders[levels[&slot]].push(slot);
    }

    let mut positions: HashMap<usize, f32> = HashMap::new();
    for layer in &orders {
        for (index, &slot) in layer.iter().enumerate() {
            positions.insert(slot, index as f32);
        }
    }
    for _ in 0..2 {
        for layer in orders.iter_mut().skip(1) {
            layer.sort_by(|&a, &b| {
                let ka = neighbor_barycenter(a, &parents, &positions);
                let kb = neighbor_barycenter(b, &parents, &positions);
                ka.total_cmp(&kb).then_with(|| a.cmp(&b))
            });
            for (index, &slot) in layer.iter().enumerate() {
                positions.insert(slot, index as f32);
            }
        }
        let layer_count = orders.len();
        for layer in orders.iter_mut().take(layer_count.saturating_sub(1)).rev() {
            layer.sort_by(|&a, &b| {
                let ka = neighbor_barycenter(a, &children, &positions);
                let kb = neighbor_barycenter(b, &children, &positions);
                ka.total_cmp(&kb).then_with(|| a.cmp(&b))
            });
            for (index, &slot) in layer.iter().enumerate() {
                positions.insert(slot, index as f32);
            }
        }
    }

    let mut layer_widths = Vec::with_capacity(orders.len());
    let mut layer_heights = Vec::with_capacity(orders.len());
    for layer in &orders {
        let width = layer
            .iter()
            .map(|&slot| cards[slot].width)
            .max()
            .unwrap_or(0);
        let height = if layer.is_empty() {
            0
        } else {
            layer.iter().map(|&slot| cards[slot].height).sum::<i32>()
                + metrics.v_gap * (layer.len() as i32 - 1)
        };
        layer_widths.push(width);
        layer_heights.push(height);
    }
    let max_height = layer_heights.iter().copied().max().unwrap_or(0);
    let mut placements = Vec::with_capacity(comp.len());
    let mut x_cursor = 0;
    for (level, layer) in orders.iter().enumerate() {
        let layer_width = layer_widths[level];
        let mut y_cursor = (max_height - layer_heights[level]) / 2;
        for &slot in layer {
            let card = &cards[slot];
            let x = x_cursor + (layer_width - card.width) / 2;
            placements.push((slot, x, y_cursor));
            y_cursor += card.height + metrics.v_gap;
        }
        x_cursor += layer_width + metrics.h_gap;
    }
    let width = if layer_widths.is_empty() {
        0
    } else {
        (x_cursor - metrics.h_gap).max(0)
    };
    ComponentBlock {
        placements,
        width,
        height: max_height,
        count: comp.len(),
    }
}

fn neighbor_barycenter(
    slot: usize,
    neighbors: &HashMap<usize, Vec<usize>>,
    positions: &HashMap<usize, f32>,
) -> f32 {
    let Some(list) = neighbors.get(&slot) else {
        return f32::INFINITY;
    };
    let mut sum = 0.0;
    let mut count = 0;
    for neighbor in list {
        if let Some(position) = positions.get(neighbor) {
            sum += position;
            count += 1;
        }
    }
    if count == 0 {
        f32::INFINITY
    } else {
        sum / count as f32
    }
}

fn layout_isolated_grid(
    slots: &[usize],
    cards: &[CardModel],
    metrics: &LayoutMetrics,
) -> ComponentBlock {
    let n = slots.len();
    let cols = ((n as f64).sqrt().ceil() as usize).clamp(1, 4);
    let rows = n.div_ceil(cols);
    let mut col_w = vec![0i32; cols];
    let mut row_h = vec![0i32; rows];
    for (index, &slot) in slots.iter().enumerate() {
        let col = index % cols;
        let row = index / cols;
        col_w[col] = col_w[col].max(cards[slot].width);
        row_h[row] = row_h[row].max(cards[slot].height);
    }
    let mut col_x = vec![0i32; cols];
    let mut x = 0;
    for col in 0..cols {
        col_x[col] = x;
        x += col_w[col] + metrics.grid_gap_x;
    }
    let width = (x - metrics.grid_gap_x).max(0);
    let mut row_y = vec![0i32; rows];
    let mut y = 0;
    for row in 0..rows {
        row_y[row] = y;
        y += row_h[row] + metrics.grid_gap_y;
    }
    let height = (y - metrics.grid_gap_y).max(0);
    let mut placements = Vec::with_capacity(n);
    for (index, &slot) in slots.iter().enumerate() {
        let col = index % cols;
        let row = index / cols;
        let card = &cards[slot];
        let x = col_x[col] + (col_w[col] - card.width) / 2;
        placements.push((slot, x, row_y[row]));
    }
    ComponentBlock {
        placements,
        width,
        height,
        count: n,
    }
}

fn inner_rect(area: Rect) -> Rect {
    Rect {
        x: area.x.saturating_add(1),
        y: area.y.saturating_add(1),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

fn toolbar_height(inner_height: u16) -> u16 {
    if inner_height >= 2 { 1 } else { 0 }
}

fn toolbar_rect(area: Rect) -> Rect {
    let inner = inner_rect(area);
    Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: toolbar_height(inner.height),
    }
}

/// Drawing area of the graph canvas (inside the frame, below the toolbar).
pub fn canvas_for(area: Rect) -> Rect {
    let inner = inner_rect(area);
    let toolbar_h = toolbar_height(inner.height);
    Rect {
        x: inner.x,
        y: inner.y.saturating_add(toolbar_h),
        width: inner.width,
        height: inner.height.saturating_sub(toolbar_h),
    }
}

fn relative_origin(
    layout: &GraphLayout,
    state: &SchemaMapState,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32) {
    let x = if layout.bounds_w <= canvas_w {
        (canvas_w - layout.bounds_w) / 2
    } else {
        -state.offset_x.clamp(0, layout.bounds_w - canvas_w)
    };
    let y = if layout.bounds_h <= canvas_h {
        (canvas_h - layout.bounds_h) / 2
    } else {
        -state.offset_y.clamp(0, layout.bounds_h - canvas_h)
    };
    (x, y)
}

fn screen_origin(layout: &GraphLayout, state: &SchemaMapState, canvas: Rect) -> (i32, i32) {
    let (rel_x, rel_y) = relative_origin(layout, state, canvas.width as i32, canvas.height as i32);
    (canvas.x as i32 + rel_x, canvas.y as i32 + rel_y)
}

/// Clamp stored pan offsets to the current layout and viewport.
pub fn clamp_view(state: &mut SchemaMapState, graph: &SchemaGraph, area: Rect) {
    let canvas = canvas_for(area);
    let canvas_w = canvas.width as i32;
    let canvas_h = canvas.height as i32;
    if canvas_w <= 0 || canvas_h <= 0 {
        return;
    }
    let layout = state.cached_layout(graph);
    let max_x = (layout.bounds_w - canvas_w).max(0);
    let max_y = (layout.bounds_h - canvas_h).max(0);
    state.offset_x = state.offset_x.clamp(0, max_x);
    state.offset_y = state.offset_y.clamp(0, max_y);
}

/// Fit the whole graph into the viewport by choosing the largest zoom that
/// fits (capped to a sensible fit level) and resetting pan.
pub fn fit_view(state: &mut SchemaMapState, graph: &SchemaGraph, area: Rect) {
    let canvas = canvas_for(area);
    let canvas_w = canvas.width as i32;
    let canvas_h = canvas.height as i32;
    if canvas_w <= 0 || canvas_h <= 0 || graph.tables.is_empty() {
        return;
    }
    let mut trial = state.clone();
    trial.offset_x = 0;
    trial.offset_y = 0;
    let top = state.zoom.clamp(0, 8);
    let fits = |trial: &mut SchemaMapState, zoom: i32| {
        trial.zoom = zoom;
        let layout = compute_layout(trial, graph);
        layout.bounds_w <= canvas_w && layout.bounds_h <= canvas_h
    };
    let mut chosen = -20i32;
    if fits(&mut trial, top) {
        chosen = top;
    } else if fits(&mut trial, -20) {
        let mut low = -20i32;
        let mut high = top - 1;
        while low <= high {
            let mid = low + (high - low) / 2;
            if fits(&mut trial, mid) {
                chosen = mid;
                low = mid + 1;
            } else {
                high = mid - 1;
            }
        }
    }
    state.zoom = chosen;
    state.offset_x = 0;
    state.offset_y = 0;
    clamp_view(state, graph, area);
}

/// Scroll just enough to bring the selected table card fully into view.
pub fn focus_selected(state: &mut SchemaMapState, graph: &SchemaGraph, area: Rect) {
    clamp_view(state, graph, area);
    let canvas = canvas_for(area);
    let canvas_w = canvas.width as i32;
    let canvas_h = canvas.height as i32;
    if canvas_w <= 0 || canvas_h <= 0 {
        return;
    }
    let layout = state.cached_layout(graph);
    let Some(slot) = layout.slot_of_table.get(state.selected).copied().flatten() else {
        return;
    };
    let card = &layout.cards[slot];
    let (rel_x, rel_y) = relative_origin(&layout, state, canvas_w, canvas_h);
    let visible = rel_x + card.x >= 0
        && rel_y + card.y >= 0
        && rel_x + card.x + card.width <= canvas_w
        && rel_y + card.y + card.height <= canvas_h;
    if visible {
        return;
    }
    let max_x = (layout.bounds_w - canvas_w).max(0);
    let max_y = (layout.bounds_h - canvas_h).max(0);
    if max_x > 0 {
        state.offset_x = (card.x + card.width / 2 - canvas_w / 2).clamp(0, max_x);
    }
    if max_y > 0 {
        state.offset_y = (card.y + card.height / 2 - canvas_h / 2).clamp(0, max_y);
    }
    clamp_view(state, graph, area);
}

/// Return the table index of the card under a terminal cell, if any.
pub fn card_at(
    area: Rect,
    state: &SchemaMapState,
    graph: &SchemaGraph,
    x: u16,
    y: u16,
) -> Option<usize> {
    let canvas = canvas_for(area);
    if x < canvas.x || y < canvas.y || x >= canvas.right() || y >= canvas.bottom() {
        return None;
    }
    let layout = state.cached_layout(graph);
    if layout.cards.is_empty() {
        return None;
    }
    let (origin_x, origin_y) = screen_origin(&layout, state, canvas);
    let local_x = x as i32 - origin_x;
    let local_y = y as i32 - origin_y;
    layout
        .cards
        .iter()
        .find(|card| {
            local_x >= card.x
                && local_x < card.x + card.width
                && local_y >= card.y
                && local_y < card.y + card.height
        })
        .map(|card| card.table)
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &SchemaMapState,
    graph: &SchemaGraph,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let layout = state.cached_layout(graph);
    let relation_label = if graph.edges.len() == 1 {
        "1 relation".to_owned()
    } else {
        format!("{} relations", graph.edges.len())
    };
    let count_label = if state.filter.is_empty() {
        format!("{} tables · {relation_label}", graph.tables.len())
    } else {
        format!(
            "{} of {} tables · {relation_label}",
            layout.cards.len(),
            graph.tables.len()
        )
    };
    let title = Line::from(vec![
        Span::styled(
            " ◆ ",
            Style::new()
                .fg(theme.accent_text())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "schema graph",
            Style::new()
                .fg(theme.foreground())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("  {count_label} "), Style::new().fg(theme.muted())),
    ]);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(title)
        .border_style(Style::new().fg(theme.border()))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    frame.render_widget(block, area);

    let toolbar = toolbar_rect(area);
    let canvas = canvas_for(area);
    if canvas.width == 0 || canvas.height == 0 {
        return;
    }
    let buf = frame.buffer_mut();
    render_toolbar(buf, toolbar, state, graph, &layout, theme);
    if layout.cards.is_empty() {
        render_empty(buf, canvas, state, graph, theme);
        return;
    }
    let (origin_x, origin_y) = screen_origin(&layout, state, canvas);
    render_edges(
        buf,
        canvas,
        &layout,
        graph,
        state,
        (origin_x, origin_y),
        theme,
    );
    render_cards(buf, canvas, &layout, state, origin_x, origin_y, theme);
    render_minimap(buf, canvas, &layout, state, theme);
}

/// Overview minimap drawn bottom-right when graph bounds exceed the viewport.
fn render_minimap(
    buf: &mut Buffer,
    canvas: Rect,
    layout: &GraphLayout,
    state: &SchemaMapState,
    theme: &Theme,
) {
    let canvas_w = canvas.width as i32;
    let canvas_h = canvas.height as i32;
    if layout.bounds_w <= canvas_w && layout.bounds_h <= canvas_h {
        return;
    }
    let map_w = usize::from(canvas.width / 4)
        .clamp(12, 28)
        .min(usize::from(canvas.width)) as i32;
    let map_h = usize::from(canvas.height / 3)
        .clamp(4, 8)
        .min(usize::from(canvas.height)) as i32;
    if map_w < 10 || map_h < 4 {
        return;
    }
    let x = canvas.right() as i32 - map_w - 1;
    let y = canvas.bottom() as i32 - map_h - 1;
    let bg = Style::new().fg(theme.foreground()).bg(theme.sidebar());
    let border = Style::new().fg(theme.muted()).bg(theme.sidebar());
    fill_cells(buf, canvas, x, y, map_w, map_h, bg);
    for xx in (x + 1)..(x + map_w - 1) {
        put_char(buf, canvas, xx, y, '─', border);
        put_char(buf, canvas, xx, y + map_h - 1, '─', border);
    }
    for yy in (y + 1)..(y + map_h - 1) {
        put_char(buf, canvas, x, yy, '│', border);
        put_char(buf, canvas, x + map_w - 1, yy, '│', border);
    }
    put_char(buf, canvas, x, y, '┌', border);
    put_char(buf, canvas, x + map_w - 1, y, '┐', border);
    put_char(buf, canvas, x, y + map_h - 1, '└', border);
    put_char(buf, canvas, x + map_w - 1, y + map_h - 1, '┘', border);
    draw_spans(
        buf,
        canvas,
        x + 2,
        y,
        map_w - 4,
        &[(
            " map ".to_owned(),
            Style::new().fg(theme.accent_text()).bg(theme.sidebar()),
        )],
    );
    let inner_x = x + 2;
    let inner_y = y + 1;
    let inner_w = (map_w - 4).max(1);
    let inner_h = (map_h - 2).max(1);
    let scale_x = |value: i32, span: i32| -> i32 {
        if span <= 1 {
            0
        } else {
            value.clamp(0, span - 1)
        }
    };
    for card in &layout.cards {
        let px = inner_x + scale_x(card.x * inner_w / layout.bounds_w.max(1), inner_w);
        let py = inner_y + scale_x(card.y * inner_h / layout.bounds_h.max(1), inner_h);
        let selected = card.table == state.selected;
        let style = Style::new()
            .fg(if selected {
                theme.highlight()
            } else {
                schema_color(theme, card.schema_color_index)
            })
            .bg(theme.sidebar());
        put_char(buf, canvas, px, py, if selected { '◆' } else { '▪' }, style);
    }
    // Viewport rectangle in graph coordinates.
    let view_x = state.offset_x.max(0);
    let view_y = state.offset_y.max(0);
    let view_w = canvas_w.min(layout.bounds_w).max(1);
    let view_h = canvas_h.min(layout.bounds_h).max(1);
    let vx = inner_x + (view_x * inner_w / layout.bounds_w.max(1)).clamp(0, inner_w - 1);
    let vy = inner_y + (view_y * inner_h / layout.bounds_h.max(1)).clamp(0, inner_h - 1);
    let vw = (view_w * inner_w / layout.bounds_w.max(1)).max(1);
    let vh = (view_h * inner_h / layout.bounds_h.max(1)).max(1);
    let accent = Style::new().fg(theme.accent()).bg(theme.sidebar());
    let right = (vx + vw - 1).min(inner_x + inner_w - 1);
    let bottom = (vy + vh - 1).min(inner_y + inner_h - 1);
    put_char(buf, canvas, vx, vy, '┌', accent);
    put_char(buf, canvas, right, vy, '┐', accent);
    put_char(buf, canvas, vx, bottom, '└', accent);
    put_char(buf, canvas, right, bottom, '┘', accent);
}

fn toolbar_row_style(theme: &Theme) -> Style {
    Style::new().fg(theme.foreground()).bg(theme.sidebar())
}

fn render_toolbar(
    buf: &mut Buffer,
    area: Rect,
    state: &SchemaMapState,
    graph: &SchemaGraph,
    layout: &GraphLayout,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let base = toolbar_row_style(theme);
    fill_cells(
        buf,
        area,
        area.x as i32,
        area.y as i32,
        area.width as i32,
        area.height as i32,
        base,
    );
    let accent_bold = Style::new()
        .fg(theme.accent_text())
        .bg(theme.sidebar())
        .add_modifier(Modifier::BOLD);
    let muted = Style::new().fg(theme.muted()).bg(theme.sidebar());
    let left_spans: Vec<(String, Style)> = if state.filtering {
        vec![
            (format!(" /{}▌", state.filter), accent_bold),
            ("  Enter apply · Esc cancel".into(), muted),
        ]
    } else if !state.filter.is_empty() {
        vec![
            (format!(" /{}", state.filter), accent_bold),
            (
                format!("  {}/{} tables", layout.cards.len(), graph.tables.len()),
                muted,
            ),
        ]
    } else {
        vec![(" / filter tables & columns".into(), muted)]
    };
    let left_w: usize = left_spans.iter().map(|(text, _)| display_width(text)).sum();
    draw_spans(
        buf,
        area,
        area.x as i32,
        area.y as i32,
        area.width as i32,
        &left_spans,
    );
    let right_text = layout
        .cards
        .iter()
        .find(|card| card.table == state.selected)
        .map(|card| {
            let table = &graph.tables[card.table];
            let relations = graph.edges_for(&table.schema, &table.name).len();
            format!(
                "{}.{} · {} cols · {} rel · zoom {} · {} · {}{} ",
                table.schema,
                table.name,
                table.columns.len(),
                relations,
                state.zoom,
                state.focus_mode_label(),
                if state.compact_layout {
                    "grid"
                } else {
                    "layered"
                },
                if state.show_edge_labels {
                    " · labels"
                } else {
                    ""
                }
            )
        });
    if let Some(right) = right_text {
        let right_w = display_width(&right);
        if left_w + right_w + 2 <= area.width as usize {
            let x = area.right() as i32 - 1 - right_w as i32;
            draw_spans(
                buf,
                area,
                x,
                area.y as i32,
                right_w as i32,
                &[(right, muted)],
            );
        }
    }
}

fn render_empty(
    buf: &mut Buffer,
    canvas: Rect,
    state: &SchemaMapState,
    graph: &SchemaGraph,
    theme: &Theme,
) {
    let heading = if graph.tables.is_empty() {
        "◇ no tables loaded".to_owned()
    } else if !state.filter.is_empty() {
        format!("◇ no tables match \"{}\"", state.filter)
    } else {
        "◇ no tables found".to_owned()
    };
    let subtitle = if graph.tables.is_empty() {
        "press r to refresh the schema"
    } else if state.filtering || !state.filter.is_empty() {
        "Esc clear filter · / change filter"
    } else {
        "r refresh · Esc back"
    };
    let lines = [
        (
            heading,
            Style::new()
                .fg(theme.accent_text())
                .bg(theme.background())
                .add_modifier(Modifier::BOLD),
        ),
        (
            subtitle.to_owned(),
            Style::new().fg(theme.muted()).bg(theme.background()),
        ),
    ];
    let start_y = canvas.y as i32 + (canvas.height as i32 - lines.len() as i32).max(0) / 2;
    for (index, (text, style)) in lines.iter().enumerate() {
        let width = display_width(text);
        let x = canvas.x as i32 + (canvas.width as i32 - width as i32).max(0) / 2;
        draw_spans(
            buf,
            canvas,
            x,
            start_y + index as i32,
            width as i32,
            &[(text.clone(), *style)],
        );
    }
}

const UP: u8 = 1;
const RIGHT: u8 = 2;
const DOWN: u8 = 4;
const LEFT: u8 = 8;

#[derive(Debug, Clone, Copy, Default)]
struct LineCell {
    bits: u8,
    hot: bool,
}

fn column_screen_row(card: &CardModel, column: &str, origin_y: i32) -> i32 {
    if let Some((_, offset)) = card.column_rows.iter().find(|(name, _)| name == column) {
        origin_y + card.y + *offset
    } else {
        origin_y + card.y + card.height / 2
    }
}

fn add_h_line(mask: &mut [LineCell], width: i32, height: i32, x1: i32, x2: i32, y: i32, hot: bool) {
    if y < 0 || y >= height {
        return;
    }
    let (a, b) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
    for x in a..=b {
        if x < 0 || x >= width {
            continue;
        }
        let mut bits = 0;
        if x > a {
            bits |= LEFT;
        }
        if x < b {
            bits |= RIGHT;
        }
        let cell = &mut mask[(y * width + x) as usize];
        cell.bits |= bits;
        if hot {
            cell.hot = true;
        }
    }
}

fn add_v_line(mask: &mut [LineCell], width: i32, height: i32, x: i32, y1: i32, y2: i32, hot: bool) {
    if x < 0 || x >= width {
        return;
    }
    let (a, b) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
    for y in a..=b {
        if y < 0 || y >= height {
            continue;
        }
        let mut bits = 0;
        if y > a {
            bits |= UP;
        }
        if y < b {
            bits |= DOWN;
        }
        let cell = &mut mask[(y * width + x) as usize];
        cell.bits |= bits;
        if hot {
            cell.hot = true;
        }
    }
}

fn line_glyph(bits: u8) -> Option<char> {
    Some(match bits {
        0 => return None,
        1 | 4 | 5 => '│',
        2 | 8 | 10 => '─',
        6 => '╭',
        12 => '╮',
        3 => '╰',
        9 => '╯',
        7 => '├',
        13 => '┤',
        14 => '┬',
        11 => '┴',
        15 => '┼',
        _ if bits & (UP | DOWN) != 0 => '│',
        _ => '─',
    })
}

fn render_edges(
    buf: &mut Buffer,
    canvas: Rect,
    layout: &GraphLayout,
    graph: &SchemaGraph,
    state: &SchemaMapState,
    origin: (i32, i32),
    theme: &Theme,
) {
    let (origin_x, origin_y) = origin;
    let canvas_w = canvas.width as i32;
    let canvas_h = canvas.height as i32;
    if canvas_w <= 0 || canvas_h <= 0 {
        return;
    }
    let mut mask = vec![LineCell::default(); (canvas_w * canvas_h) as usize];
    let mut arrows: Vec<(i32, i32, char, bool)> = Vec::new();
    let mut labels: Vec<(i32, i32, i32, String, bool)> = Vec::new();

    for edge in &layout.edges {
        let parent = &layout.cards[edge.parent];
        let child = &layout.cards[edge.child];
        let graph_edge = &graph.edges[edge.edge];
        let hot = parent.table == state.selected || child.table == state.selected;
        let sy = column_screen_row(parent, &graph_edge.to_column, origin_y) - canvas.y as i32;
        let ey = column_screen_row(child, &graph_edge.from_column, origin_y) - canvas.y as i32;
        let parent_left = origin_x + parent.x - canvas.x as i32;
        let parent_right = parent_left + parent.width;
        let child_left = origin_x + child.x - canvas.x as i32;
        let child_right = child_left + child.width;

        let overlapping = !(parent_right <= child_left || child_right <= parent_left);
        let loop_mode = parent.table == child.table || overlapping;
        let (start_col, end_col, arrow_char) = if loop_mode {
            (parent_right, child_right, '◀')
        } else if parent_right <= child_left {
            (parent_right, child_left - 1, '▶')
        } else {
            (parent_left - 1, child_right, '◀')
        };

        if loop_mode {
            let bulge = 4 + (ey - sy).abs() / 2;
            let loop_x = start_col.max(end_col) + bulge;
            if sy == ey {
                let bend_y = ey + 2;
                add_h_line(&mut mask, canvas_w, canvas_h, start_col, loop_x, sy, hot);
                add_v_line(&mut mask, canvas_w, canvas_h, loop_x, sy, bend_y, hot);
                add_h_line(&mut mask, canvas_w, canvas_h, loop_x, end_col, bend_y, hot);
                add_v_line(&mut mask, canvas_w, canvas_h, end_col, ey, bend_y, hot);
            } else {
                add_h_line(&mut mask, canvas_w, canvas_h, start_col, loop_x, sy, hot);
                add_v_line(&mut mask, canvas_w, canvas_h, loop_x, sy, ey, hot);
                add_h_line(&mut mask, canvas_w, canvas_h, loop_x, end_col, ey, hot);
            }
        } else if sy == ey {
            add_h_line(&mut mask, canvas_w, canvas_h, start_col, end_col, sy, hot);
        } else {
            let mid_x = (start_col + end_col) / 2;
            add_h_line(&mut mask, canvas_w, canvas_h, start_col, mid_x, sy, hot);
            add_v_line(&mut mask, canvas_w, canvas_h, mid_x, sy, ey, hot);
            add_h_line(&mut mask, canvas_w, canvas_h, mid_x, end_col, ey, hot);
        }
        if end_col >= 0 && end_col < canvas_w && ey >= 0 && ey < canvas_h {
            arrows.push((end_col, ey, arrow_char, hot));
        }
        if (hot || state.show_edge_labels) && !loop_mode && !graph_edge.from_column.is_empty() {
            let (label_x, label_y, max_w) = if parent_right <= child_left {
                (
                    start_col + 1,
                    if sy > 0 { sy - 1 } else { sy + 1 },
                    end_col - start_col - 2,
                )
            } else {
                (
                    end_col + 1,
                    if ey > 0 { ey - 1 } else { ey + 1 },
                    start_col - end_col - 2,
                )
            };
            if max_w >= 3 && label_y >= 0 && label_y < canvas_h {
                let text = if hot {
                    format!(
                        "{}.{} → {}.{}",
                        graph_edge.from_table,
                        graph_edge.from_column,
                        graph_edge.to_table,
                        graph_edge.to_column
                    )
                } else {
                    graph_edge.from_column.clone()
                };
                labels.push((label_x, label_y, max_w, text, hot));
            }
        }
    }

    let normal_style = Style::new().fg(theme.muted());
    let hot_style = Style::new()
        .fg(theme.highlight())
        .add_modifier(Modifier::BOLD);
    for row in 0..canvas_h {
        for col in 0..canvas_w {
            let cell = mask[(row * canvas_w + col) as usize];
            let Some(glyph) = line_glyph(cell.bits) else {
                continue;
            };
            let style = if cell.hot { hot_style } else { normal_style };
            if let Some(target) = buf.cell_mut((
                (canvas.x as i32 + col) as u16,
                (canvas.y as i32 + row) as u16,
            )) {
                target.set_char(glyph);
                target.set_style(style);
            }
        }
    }
    for (col, row, glyph, hot) in arrows {
        let style = if hot { hot_style } else { normal_style };
        if let Some(target) = buf.cell_mut((
            (canvas.x as i32 + col) as u16,
            (canvas.y as i32 + row) as u16,
        )) {
            target.set_char(glyph);
            target.set_style(style);
        }
    }
    let label_style = Style::new()
        .fg(theme.highlight())
        .bg(theme.background())
        .add_modifier(Modifier::BOLD);
    let muted_label_style = Style::new().fg(theme.muted()).bg(theme.background());
    for (x, y, max_w, text, hot) in labels {
        let text = truncate_display(&text, max_w as usize);
        let width = display_width(&text) as i32;
        let screen_x = canvas.x as i32 + x;
        let screen_y = canvas.y as i32 + y;
        draw_spans(
            buf,
            canvas,
            screen_x,
            screen_y,
            width,
            &[(text, if hot { label_style } else { muted_label_style })],
        );
    }
}

fn schema_color(theme: &Theme, index: usize) -> Color {
    match index % 6 {
        0 => theme.accent(),
        1 => theme.success(),
        2 => theme.highlight(),
        3 => theme.null_value(),
        4 => theme.function(),
        _ => theme.string(),
    }
}

fn contrasting_color(color: Color) -> Color {
    match color {
        Color::Rgb(r, g, b) => {
            let luminance = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
            if luminance > 0.56 {
                Color::Black
            } else {
                Color::White
            }
        }
        Color::Reset
        | Color::Black
        | Color::Blue
        | Color::Red
        | Color::Magenta
        | Color::DarkGray => Color::White,
        _ => Color::Black,
    }
}

fn fill_cells(buf: &mut Buffer, clip: Rect, x: i32, y: i32, width: i32, height: i32, style: Style) {
    let x0 = x.max(clip.x as i32);
    let y0 = y.max(clip.y as i32);
    let x1 = (x + width).min(clip.right() as i32);
    let y1 = (y + height).min(clip.bottom() as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for yy in y0..y1 {
        for xx in x0..x1 {
            if let Some(cell) = buf.cell_mut((xx as u16, yy as u16)) {
                cell.set_char(' ');
                cell.set_style(style);
            }
        }
    }
}

fn put_char(buf: &mut Buffer, clip: Rect, x: i32, y: i32, ch: char, style: Style) {
    if x < clip.x as i32
        || y < clip.y as i32
        || x >= clip.right() as i32
        || y >= clip.bottom() as i32
    {
        return;
    }
    if let Some(cell) = buf.cell_mut((x as u16, y as u16)) {
        cell.set_char(ch);
        cell.set_style(style);
    }
}

fn draw_spans(
    buf: &mut Buffer,
    clip: Rect,
    x: i32,
    y: i32,
    max_width: i32,
    spans: &[(String, Style)],
) {
    if max_width <= 0 || y < clip.y as i32 || y >= clip.bottom() as i32 {
        return;
    }
    let mut column = 0i32;
    for (text, style) in spans {
        for ch in text.chars() {
            let width = ch.width().unwrap_or(0) as i32;
            if width <= 0 {
                continue;
            }
            if column + width > max_width {
                return;
            }
            let screen_x = x + column;
            if screen_x >= clip.right() as i32 {
                return;
            }
            if screen_x >= clip.x as i32 && screen_x + width <= clip.right() as i32 {
                buf.set_stringn(
                    screen_x as u16,
                    y as u16,
                    ch.to_string(),
                    width as usize,
                    *style,
                );
            }
            column += width;
        }
    }
}

fn render_cards(
    buf: &mut Buffer,
    canvas: Rect,
    layout: &GraphLayout,
    state: &SchemaMapState,
    origin_x: i32,
    origin_y: i32,
    theme: &Theme,
) {
    let mut related = HashSet::new();
    related.insert(state.selected);
    for edge in &layout.edges {
        let parent = layout.cards[edge.parent].table;
        let child = layout.cards[edge.child].table;
        if parent == state.selected {
            related.insert(child);
        }
        if child == state.selected {
            related.insert(parent);
        }
    }
    let dim_unrelated = layout.cards.len() > 1;
    for card in &layout.cards {
        let sx = origin_x + card.x;
        let sy = origin_y + card.y;
        let width = card.width;
        let height = card.height;
        if sx + width <= canvas.x as i32
            || sx >= canvas.right() as i32
            || sy + height <= canvas.y as i32
            || sy >= canvas.bottom() as i32
        {
            continue;
        }
        let selected = card.table == state.selected;
        let dimmed = dim_unrelated && !related.contains(&card.table);
        let color = schema_color(theme, card.schema_color_index);
        let text_on = contrasting_color(color);
        let border_color = if selected { theme.highlight() } else { color };
        let mut border_style = Style::new().fg(border_color).bg(theme.background());
        if selected {
            border_style = border_style.add_modifier(Modifier::BOLD);
        }
        if dimmed {
            border_style = border_style.add_modifier(Modifier::DIM);
        }
        let body_style = Style::new()
            .fg(if dimmed {
                theme.muted()
            } else {
                theme.foreground()
            })
            .bg(theme.sidebar());
        let mut header_style = Style::new().fg(text_on).bg(color);
        if dimmed {
            header_style = header_style.add_modifier(Modifier::DIM);
        }

        fill_cells(
            buf,
            canvas,
            sx + 1,
            sy + 1,
            width - 2,
            height - 2,
            body_style,
        );
        fill_cells(buf, canvas, sx + 1, sy + 1, width - 2, 1, header_style);

        let (
            top_left,
            top_right,
            bottom_left,
            bottom_right,
            horizontal,
            vertical,
            mid_left,
            mid_right,
        ) = if selected {
            ('╔', '╗', '╚', '╝', '═', '║', '╠', '╣')
        } else {
            ('╭', '╮', '╰', '╯', '─', '│', '├', '┤')
        };
        for xx in 0..width {
            let x = sx + xx;
            let top = if xx == 0 {
                top_left
            } else if xx == width - 1 {
                top_right
            } else {
                horizontal
            };
            let bottom = if xx == 0 {
                bottom_left
            } else if xx == width - 1 {
                bottom_right
            } else {
                horizontal
            };
            put_char(buf, canvas, x, sy, top, border_style);
            put_char(buf, canvas, x, sy + height - 1, bottom, border_style);
        }
        for yy in 1..height - 1 {
            let y = sy + yy;
            put_char(buf, canvas, sx, y, vertical, border_style);
            if width > 1 {
                put_char(buf, canvas, sx + width - 1, y, vertical, border_style);
            }
        }
        let separator_y = sy + 2;
        put_char(buf, canvas, sx, separator_y, mid_left, border_style);
        if width > 1 {
            put_char(
                buf,
                canvas,
                sx + width - 1,
                separator_y,
                mid_right,
                border_style,
            );
        }
        for xx in 1..width - 1 {
            put_char(buf, canvas, sx + xx, separator_y, horizontal, border_style);
        }

        let content_x = sx + 2;
        let content_w = card.content_width;
        let subtitle_w = display_width(&card.subtitle) as i32;
        let title_max = (content_w - subtitle_w - 1).max(0);
        if title_max > 0 {
            let title = truncate_display(&card.title, title_max as usize);
            draw_spans(
                buf,
                canvas,
                content_x,
                sy + 1,
                title_max,
                &[(title, header_style.add_modifier(Modifier::BOLD))],
            );
        }
        if content_w > subtitle_w {
            let subtitle_x = content_x + content_w - subtitle_w;
            draw_spans(
                buf,
                canvas,
                subtitle_x,
                sy + 1,
                subtitle_w,
                &[(card.subtitle.clone(), header_style)],
            );
        }

        for (index, row) in card.rows.iter().enumerate() {
            let y = sy + 3 + index as i32;
            match row {
                CardRow::Column {
                    badge,
                    name,
                    data_type,
                } => {
                    let badge_text = match badge {
                        Badge::Pk => "PK",
                        Badge::Fk => "FK",
                        Badge::None => "  ",
                    };
                    let badge_mod = if dimmed {
                        Modifier::DIM
                    } else {
                        Modifier::BOLD
                    };
                    let badge_style = match badge {
                        Badge::Pk => Style::new()
                            .fg(theme.highlight())
                            .bg(theme.sidebar())
                            .add_modifier(badge_mod),
                        Badge::Fk => Style::new()
                            .fg(theme.accent_text())
                            .bg(theme.sidebar())
                            .add_modifier(badge_mod),
                        Badge::None => body_style,
                    };
                    let name_style = if matches!(badge, Badge::Pk | Badge::Fk) {
                        body_style.add_modifier(if dimmed {
                            Modifier::DIM
                        } else {
                            Modifier::BOLD
                        })
                    } else {
                        body_style
                    };
                    let type_style = Style::new().fg(theme.muted()).bg(theme.sidebar());
                    let name_text = pad_display(name, card.name_w);
                    let type_max = content_w - (4 + card.name_w as i32);
                    let type_text = if type_max > 0 {
                        truncate_display(data_type, type_max as usize)
                    } else {
                        String::new()
                    };
                    let spans = vec![
                        (badge_text.to_owned(), badge_style),
                        (" ".to_owned(), body_style),
                        (name_text, name_style),
                        (" ".to_owned(), body_style),
                        (type_text, type_style),
                    ];
                    draw_spans(buf, canvas, content_x, y, content_w, &spans);
                }
                CardRow::Note(text) => {
                    let style = Style::new().fg(theme.muted()).bg(theme.sidebar());
                    draw_spans(
                        buf,
                        canvas,
                        content_x,
                        y,
                        content_w,
                        &[(truncate_display(text, content_w as usize), style)],
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SchemaMapState, canvas_for, card_at, clamp_view, compute_layout, render};
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_db::schema_graph::{GraphColumn, GraphEdge, GraphTable, SchemaGraph};
    use ratatui::layout::Rect;

    fn col(name: &str, data_type: &str, pk: bool) -> GraphColumn {
        GraphColumn {
            name: name.into(),
            data_type: data_type.into(),
            pk,
            nullable: !pk,
            default: None,
        }
    }

    fn graph() -> SchemaGraph {
        SchemaGraph {
            tables: vec![
                GraphTable {
                    schema: "public".into(),
                    name: "users".into(),
                    columns: vec![
                        GraphColumn {
                            default: Some("nextval('users_id_seq'::regclass)".into()),
                            ..col("id", "integer", true)
                        },
                        col("name", "text", false),
                    ],
                },
                GraphTable {
                    schema: "public".into(),
                    name: "orders".into(),
                    columns: vec![
                        col("id", "integer", true),
                        col("user_id", "integer", false),
                        col("note", "text", false),
                    ],
                },
            ],
            edges: vec![GraphEdge {
                from_schema: "public".into(),
                from_table: "orders".into(),
                from_column: "user_id".into(),
                to_schema: "public".into(),
                to_table: "users".into(),
                to_column: "id".into(),
            }],
        }
    }

    #[test]
    fn cached_layout_reuses_until_state_changes() {
        let graph = graph();
        let mut state = SchemaMapState::default();
        let first = state.cached_layout(&graph);
        let second = state.cached_layout(&graph);
        assert!(std::rc::Rc::ptr_eq(&first, &second));
        state.zoom = state.zoom.saturating_add(1);
        let third = state.cached_layout(&graph);
        assert!(!std::rc::Rc::ptr_eq(&first, &third));
    }

    #[test]
    fn state_navigation_filtering_and_zoom() {
        let graph = graph();
        let mut state = SchemaMapState::default();
        assert_eq!(state.filtered_indices(&graph), vec![0, 1]);
        state.select_next(true, &graph);
        assert_eq!(state.selected, 1);
        state.select_next(true, &graph);
        assert_eq!(state.selected, 0);
        state.select_next(false, &graph);
        assert_eq!(state.selected, 1);
        state.select_edge(false, &graph);
        assert_eq!(state.selected, 0);
        state.select_edge(true, &graph);
        assert_eq!(state.selected, 1);

        state.filter = "order".into();
        assert_eq!(state.filtered_indices(&graph), vec![1]);
        state.selected = 0;
        state.normalize_selection(&graph);
        assert_eq!(state.selected, 1);

        state.filter = "name".into();
        assert_eq!(state.filtered_indices(&graph), vec![0]);
        state.filter = "missing".into();
        assert!(state.filtered_indices(&graph).is_empty());

        let mut zoom = SchemaMapState::default();
        assert_eq!(zoom.zoom, 0);
        for _ in 0..5 {
            zoom.zoom_in();
        }
        assert_eq!(zoom.zoom, 5);
        for _ in 0..7 {
            zoom.zoom_out();
        }
        assert_eq!(zoom.zoom, -2);
    }

    #[test]
    fn layered_layout_places_parent_left_of_child() {
        let state = SchemaMapState {
            zoom: 1,
            ..Default::default()
        };
        let layout = compute_layout(&state, &graph());
        assert_eq!(layout.cards.len(), 2);
        let users = &layout.cards[layout.slot_of_table[0].unwrap()];
        let orders = &layout.cards[layout.slot_of_table[1].unwrap()];
        assert!(users.x + users.width <= orders.x, "parent left of child");
        assert!(users.column_rows.iter().any(|(name, _)| name == "id"));
        assert!(orders.column_rows.iter().any(|(name, _)| name == "user_id"));
        assert!(layout.bounds_w > orders.x + orders.width);
    }

    #[test]
    fn renders_graph_cards_badges_and_straight_links() {
        let state = SchemaMapState {
            zoom: 1,
            ..Default::default()
        };
        let rendered = render_to_string(100, 30, |frame| {
            render(frame, frame.area(), &state, &graph(), &Theme::default());
        });
        assert!(rendered.contains("schema graph"), "{rendered}");
        assert!(rendered.contains("users"), "{rendered}");
        assert!(rendered.contains("orders"), "{rendered}");
        assert!(rendered.contains("PK"), "{rendered}");
        assert!(rendered.contains("FK"), "{rendered}");
        assert!(rendered.contains("user_id"), "{rendered}");
        assert!(rendered.contains("integer"), "{rendered}");
        assert!(rendered.contains('▶'), "{rendered}");
        assert!(
            rendered
                .chars()
                .any(|ch| matches!(ch, '╭' | '╮' | '╰' | '╯' | '├' | '┤' | '┬' | '┴' | '┼')),
            "expected orthogonal connector elbows:\n{rendered}"
        );
        assert!(
            !rendered
                .chars()
                .any(|ch| ('\u{2800}'..='\u{28FF}').contains(&ch)),
            "straight links must not use braille dots:\n{rendered}"
        );
    }

    #[test]
    fn compact_zoom_shows_keys_and_hides_long_column_lists() {
        let mut graph = graph();
        graph.tables[1].columns = (0..12)
            .map(|i| col(&format!("c{i}"), "text", i == 0))
            .collect();
        let compact = SchemaMapState {
            zoom: -1,
            ..Default::default()
        };
        let rendered = render_to_string(100, 30, |frame| {
            render(frame, frame.area(), &compact, &graph, &Theme::default());
        });
        assert!(rendered.contains("+"), "{rendered}");
        assert!(rendered.contains("more"), "{rendered}");
        assert!(!rendered.contains("c10"), "{rendered}");

        let full = SchemaMapState {
            zoom: 2,
            ..Default::default()
        };
        let rendered = render_to_string(100, 40, |frame| {
            render(frame, frame.area(), &full, &graph, &Theme::default());
        });
        assert!(rendered.contains("c11"), "{rendered}");
    }

    #[test]
    fn schema_graph_snapshot() {
        let state = SchemaMapState {
            selected: 1,
            ..Default::default()
        };
        let rendered = render_to_string(90, 24, |frame| {
            render(frame, frame.area(), &state, &graph(), &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn fit_view_fits_graph_and_resets_pan() {
        use super::{canvas_for, compute_layout, fit_view};
        let mut state = SchemaMapState {
            zoom: 6,
            offset_x: 100,
            offset_y: 100,
            ..Default::default()
        };
        let area = Rect::new(0, 0, 80, 24);
        fit_view(&mut state, &graph(), area);
        let canvas = canvas_for(area);
        let layout = compute_layout(&state, &graph());
        assert!(
            layout.bounds_w <= canvas.width as i32,
            "bounds {}x{} canvas {}x{}",
            layout.bounds_w,
            layout.bounds_h,
            canvas.width,
            canvas.height
        );
        assert!(
            layout.bounds_h <= canvas.height as i32,
            "bounds {}x{} canvas {}x{}",
            layout.bounds_w,
            layout.bounds_h,
            canvas.width,
            canvas.height
        );
        assert_eq!(state.offset_x, 0);
        assert_eq!(state.offset_y, 0);
    }

    #[test]
    fn renders_empty_and_filter_miss_states() {
        let state = SchemaMapState::default();
        let rendered = render_to_string(80, 24, |frame| {
            render(
                frame,
                frame.area(),
                &state,
                &SchemaGraph::default(),
                &Theme::default(),
            );
        });
        assert!(rendered.contains("no tables loaded"), "{rendered}");

        let state = SchemaMapState {
            filter: "missing".into(),
            ..Default::default()
        };
        let rendered = render_to_string(80, 24, |frame| {
            render(frame, frame.area(), &state, &graph(), &Theme::default());
        });
        assert!(rendered.contains("no tables match"), "{rendered}");
    }

    #[test]
    fn minimap_renders_when_graph_overflows_viewport() {
        let mut graph = graph();
        for i in 0..20 {
            graph.tables.push(GraphTable {
                schema: "public".into(),
                name: format!("table_{i}"),
                columns: vec![col("id", "integer", true), col("name", "text", false)],
            });
        }
        let state = SchemaMapState {
            zoom: 1,
            ..Default::default()
        };
        let rendered = render_to_string(60, 18, |frame| {
            render(frame, frame.area(), &state, &graph, &Theme::default());
        });
        assert!(rendered.contains(" map "), "{rendered}");
        assert!(
            rendered.contains('▪') || rendered.contains('◆'),
            "{rendered}"
        );
    }

    #[test]
    fn pan_clamp_and_card_hit_test_use_same_layout() {
        let mut graph = graph();
        for i in 0..20 {
            graph.tables.push(GraphTable {
                schema: "public".into(),
                name: format!("table_{i}"),
                columns: vec![col("id", "integer", true), col("name", "text", false)],
            });
        }
        let area = Rect::new(0, 0, 60, 20);
        let mut state = SchemaMapState {
            zoom: 1,
            offset_x: 500,
            offset_y: 500,
            ..Default::default()
        };
        clamp_view(&mut state, &graph, area);
        let canvas = canvas_for(area);
        assert!(state.offset_x > 0);
        assert!(state.offset_y > 0);

        state.offset_x = 0;
        state.offset_y = 0;
        let layout = compute_layout(&state, &graph);
        let card = layout
            .cards
            .iter()
            .find(|card| card.table == 0)
            .expect("users card");
        let canvas_x = canvas.x as i32 + (canvas.width as i32 - layout.bounds_w).max(0) / 2;
        let canvas_y = canvas.y as i32 + (canvas.height as i32 - layout.bounds_h).max(0) / 2;
        let x = (canvas_x + card.x + 1) as u16;
        let y = (canvas_y + card.y + 1) as u16;
        if x < canvas.right() && y < canvas.bottom() {
            assert_eq!(card_at(area, &state, &graph, x, y), Some(0));
        }
    }
}
