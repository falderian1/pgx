use serde_json::Value;

/// True when every non-null, non-empty value in a column parses as a number.
pub fn numeric_column(rows: &[Vec<Option<String>>], column: usize) -> bool {
    let mut seen = false;
    for row in rows {
        if let Some(Some(value)) = row.get(column) {
            if value.is_empty() {
                continue;
            }
            seen = true;
            if value.parse::<f64>().is_err() {
                return false;
            }
        }
    }
    seen
}

/// Stable sort on loaded rows. NULLs sort last; numeric columns sort numerically.
pub fn sort_rows(rows: &mut [Vec<Option<String>>], column: usize, descending: bool) {
    let numeric = numeric_column(rows, column);
    rows.sort_by(|left, right| {
        let a = left.get(column).and_then(|value| value.as_ref());
        let b = right.get(column).and_then(|value| value.as_ref());
        match (a, b) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(x), Some(y)) => {
                let order = if numeric {
                    x.parse::<f64>()
                        .unwrap_or(f64::NAN)
                        .partial_cmp(&y.parse::<f64>().unwrap_or(f64::NAN))
                        .unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    x.cmp(y)
                };
                if descending { order.reverse() } else { order }
            }
        }
    });
}

pub fn matching_rows(rows: &[Vec<Option<String>>], query: &str) -> Vec<usize> {
    if query.is_empty() {
        return (0..rows.len()).collect();
    }
    let needle = query.to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, row)| {
            row.iter()
                .flatten()
                .any(|value| value.to_lowercase().contains(&needle))
        })
        .map(|(index, _)| index)
        .collect()
}

pub fn pretty_cell(value: &str) -> String {
    match serde_json::from_str::<Value>(value) {
        Ok(parsed) => serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| value.to_owned()),
        Err(_) => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{matching_rows, numeric_column, pretty_cell, sort_rows};

    fn rows() -> Vec<Vec<Option<String>>> {
        vec![
            vec![Some("10".into()), None],
            vec![Some("2".into()), Some("ada".into())],
            vec![Some("1".into()), Some("grace".into())],
        ]
    }

    #[test]
    fn detects_numeric_columns() {
        assert!(numeric_column(&rows(), 0));
        assert!(!numeric_column(&rows(), 1));
    }

    #[test]
    fn sorts_numerically_with_nulls_last() {
        let mut data = rows();
        sort_rows(&mut data, 0, false);
        assert_eq!(data[0][0].as_deref(), Some("1"));
        assert_eq!(data[2][0].as_deref(), Some("10"));
        assert_eq!(data[2][1], None);
    }

    #[test]
    fn searches_case_insensitively() {
        assert_eq!(matching_rows(&rows(), "ADA"), vec![1]);
        let unicode = vec![vec![Some("Über".into())], vec![Some("plain".into())]];
        assert_eq!(matching_rows(&unicode, "über"), vec![0]);
    }

    #[test]
    fn pretty_prints_json() {
        let pretty = pretty_cell("{\"a\":1}");
        assert!(pretty.contains('\n'));
        assert_eq!(pretty_cell("plain"), "plain");
    }
}
