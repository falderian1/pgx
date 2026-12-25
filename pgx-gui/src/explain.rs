//! Lightweight EXPLAIN plan formatting for the GUI: tree indentation,
//! extracted cost/timing, and slowest-node callout.

#[derive(Debug, Clone, PartialEq)]
struct PlanStats {
    cost: Option<f64>,
    actual_ms: Option<f64>,
    rows: Option<u64>,
}

fn parse_stats(line: &str) -> PlanStats {
    let mut stats = PlanStats {
        cost: None,
        actual_ms: None,
        rows: None,
    };
    if let Some(start) = line.find("cost=")
        && let Some(rest) = line.get(start + 5..)
        && let Some(end) = rest.find("..")
        && let Some(cost_end) = rest[end + 2..]
            .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
            .or(Some(rest.len().saturating_sub(end + 2)))
    {
        stats.cost = rest[end + 2..end + 2 + cost_end].parse().ok();
    }
    if let Some(start) = line.find("actual time=")
        && let Some(rest) = line.get(start + "actual time=".len()..)
        && let Some((_, end)) = rest.split_once("..")
    {
        let value: String = end
            .chars()
            .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
            .collect();
        stats.actual_ms = value.parse().ok();
    }
    if let Some(start) = line.find("rows=")
        && let Some(rest) = line.get(start + 5..)
    {
        let value: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        stats.rows = value.parse().ok();
    }
    stats
}

/// Format an EXPLAIN text result with tree glyphs and slowest-node marker.
pub fn format_plan(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let parsed: Vec<PlanStats> = lines.iter().map(|line| parse_stats(line)).collect();
    let slowest = parsed
        .iter()
        .enumerate()
        .filter_map(|(index, stats)| stats.actual_ms.map(|ms| (index, ms)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = String::from("EXPLAIN plan\n");
    let total_cost = parsed.iter().filter_map(|s| s.cost).fold(0.0_f64, f64::max);
    let total_actual = parsed
        .iter()
        .filter_map(|s| s.actual_ms)
        .fold(0.0_f64, f64::max);
    if total_cost > 0.0 {
        out.push_str(&format!("  peak cost: {total_cost:.2}\n"));
    }
    if total_actual > 0.0 {
        out.push_str(&format!("  total actual: {total_actual:.3} ms\n"));
    }
    out.push('\n');
    let mut prev_indent = 0usize;
    for (index, line) in lines.iter().enumerate() {
        let leading = line.len() - line.trim_start().len();
        let indent = leading / 2;
        let body = line.trim_start().trim_start_matches("->").trim_start();
        let is_root = index == 0 && !line.trim_start().starts_with("->");
        let glyph = if is_root {
            "▣".to_owned()
        } else if indent < prev_indent
            || (index + 1 < lines.len()
                && lines[index + 1]
                    .len()
                    .saturating_sub(lines[index + 1].trim_start().len())
                    > leading)
        {
            format!("{}└─", "  ".repeat(indent))
        } else {
            format!("{}├─", "  ".repeat(indent))
        };
        let stats = &parsed[index];
        let mut detail = Vec::new();
        if let Some(cost) = stats.cost {
            detail.push(format!("cost {cost:.2}"));
        }
        if let Some(rows) = stats.rows {
            detail.push(format!("rows {rows}"));
        }
        if let Some(ms) = stats.actual_ms {
            detail.push(format!("{ms:.3} ms"));
        }
        let marker = slowest.is_some_and(|(slow_index, _)| slow_index == index);
        out.push_str(&format!(
            "{glyph} {body}{}{}\n",
            if detail.is_empty() {
                String::new()
            } else {
                format!("   [{}]", detail.join(" · "))
            },
            if marker { "   ◀ slowest" } else { "" }
        ));
        prev_indent = indent;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::format_plan;

    #[test]
    fn marks_slowest_node_and_extracts_stats() {
        let text = "Seq Scan on users  (cost=0.00..35.50 rows=2550 width=4) (actual time=0.010..0.500 rows=10 loops=1)\n  ->  Index Scan using idx  (cost=0.10..1.00 rows=1 width=4) (actual time=0.001..4.200 rows=1 loops=1)";
        let formatted = format_plan(text);
        assert!(formatted.contains("EXPLAIN plan"), "{formatted}");
        assert!(formatted.contains("peak cost"), "{formatted}");
        assert!(formatted.contains("slowest"), "{formatted}");
        assert!(formatted.contains("4.200 ms"), "{formatted}");
    }
}
