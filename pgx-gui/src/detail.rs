//! Parse `pgx-db` relation detail text into sections for the Fieldnote inspector.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailColumn {
    pub name: String,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetailDoc {
    pub kind: String,
    pub path: String,
    pub columns: Vec<DetailColumn>,
    pub indexes: Vec<String>,
    pub constraints: Vec<String>,
    pub total_size: Option<String>,
}

impl DetailDoc {
    pub fn title_and_schema(&self) -> (String, String) {
        match self.path.rsplit_once('.') {
            Some((schema, title)) => (title.to_owned(), schema.to_owned()),
            None => (self.path.clone(), String::new()),
        }
    }

    pub fn is_primary_key(&self, column: &str) -> bool {
        let wanted = column.trim_matches('"').to_ascii_lowercase();
        self.constraints.iter().any(|constraint| {
            let trimmed = constraint.trim();
            if !trimmed.to_ascii_uppercase().starts_with("PRIMARY KEY") {
                return false;
            }
            let Some(open) = trimmed.find('(') else {
                return false;
            };
            let Some(close) = trimmed[open + 1..].find(')') else {
                return false;
            };
            let columns = &trimmed[open + 1..open + 1 + close];
            columns.split(',').any(|part| {
                part.trim()
                    .trim_matches('"')
                    .to_ascii_lowercase()
                    .eq(&wanted)
            })
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    Columns,
    Indexes,
    Constraints,
}

pub fn parse_detail(text: &str) -> DetailDoc {
    let mut doc = DetailDoc::default();
    let mut section = Section::None;
    let mut current_column: Option<usize> = None;
    let mut current_field: Option<(usize, usize)> = None;
    let mut current_entry: Option<usize> = None;

    for raw in text.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if !raw.starts_with(' ') {
            if let Some((kind, path)) = raw.split_once(' ')
                && doc.kind.is_empty()
            {
                doc.kind = kind.to_owned();
                doc.path = path.trim().to_owned();
                continue;
            }
            if let Some(size) = raw.strip_prefix("Total size:") {
                doc.total_size = Some(size.trim().to_owned());
                section = Section::None;
                continue;
            }
            match raw.trim_end() {
                "Columns:" => section = Section::Columns,
                "Indexes:" => section = Section::Indexes,
                "Constraints:" | "Foreign-key constraints:" => section = Section::Constraints,
                _ => section = Section::None,
            }
            current_column = None;
            current_field = None;
            current_entry = None;
            continue;
        }

        let indent = raw.chars().take_while(|ch| *ch == ' ').count();
        let body = raw.trim_start();
        match section {
            Section::Columns => {
                if indent <= 2 {
                    doc.columns.push(DetailColumn {
                        name: body.to_owned(),
                        fields: Vec::new(),
                    });
                    current_column = Some(doc.columns.len() - 1);
                    current_field = None;
                } else if let Some(col) = current_column {
                    if indent > 4 {
                        if let Some((col, field)) = current_field {
                            let value = &mut doc.columns[col].fields[field].1;
                            if !value.is_empty() {
                                value.push(' ');
                            }
                            value.push_str(body);
                        }
                    } else if let Some((label, value)) = body.split_once(':') {
                        let value = value.trim().to_owned();
                        doc.columns[col]
                            .fields
                            .push((label.trim().to_owned(), value));
                        current_field = Some((col, doc.columns[col].fields.len() - 1));
                    } else if let Some((col, field)) = current_field {
                        let value = &mut doc.columns[col].fields[field].1;
                        if !value.is_empty() {
                            value.push(' ');
                        }
                        value.push_str(body);
                    }
                }
            }
            Section::Indexes => {
                if indent <= 2 {
                    doc.indexes.push(body.to_owned());
                    current_entry = Some(doc.indexes.len() - 1);
                } else if let Some(index) = current_entry {
                    let entry = &mut doc.indexes[index];
                    if !entry.is_empty() {
                        entry.push(' ');
                    }
                    entry.push_str(body);
                }
            }
            Section::Constraints => {
                if indent <= 2 {
                    doc.constraints.push(body.to_owned());
                    current_entry = Some(doc.constraints.len() - 1);
                } else if let Some(index) = current_entry {
                    let entry = &mut doc.constraints[index];
                    if !entry.is_empty() {
                        entry.push(' ');
                    }
                    entry.push_str(body);
                }
            }
            Section::None => {}
        }
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::parse_detail;

    const SAMPLE: &str = concat!(
        "table messages-manage-service.migrations\n",
        "Columns:\n",
        "  id\n",
        "    type:    integer\n",
        "    null:    not null\n",
        "    default: nextval('\"messages-manage-service\".migrations_id_seq'::regclass)\n",
        "  timestamp\n",
        "    type:    bigint\n",
        "    null:    not null\n",
        "Indexes:\n",
        "  CREATE UNIQUE INDEX pk ON migrations USING btree (id)\n",
        "Constraints:\n",
        "  PRIMARY KEY (id)\n",
        "Total size: 32 kB"
    );

    #[test]
    fn parses_cards_sections_and_primary_key() {
        let doc = parse_detail(SAMPLE);
        assert_eq!(doc.kind, "table");
        assert_eq!(doc.path, "messages-manage-service.migrations");
        assert_eq!(
            doc.title_and_schema(),
            ("migrations".into(), "messages-manage-service".into())
        );
        assert_eq!(doc.columns.len(), 2);
        assert_eq!(doc.columns[0].name, "id");
        assert!(doc.is_primary_key("id"));
        assert!(!doc.is_primary_key("timestamp"));
        assert_eq!(doc.indexes.len(), 1);
        assert_eq!(doc.constraints, vec!["PRIMARY KEY (id)"]);
        assert_eq!(doc.total_size.as_deref(), Some("32 kB"));
    }

    #[test]
    fn joins_wrapped_continuation_lines() {
        let text = concat!(
            "table public.t\n",
            "Columns:\n",
            "  payload\n",
            "    default: nextval('a\n",
            "             b'::regclass)\n"
        );
        let doc = parse_detail(text);
        assert_eq!(doc.columns.len(), 1);
        assert_eq!(doc.columns[0].fields[0].1, "nextval('a b'::regclass)");
    }
}
