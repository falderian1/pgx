//! Lightweight statement context for completion: alias map and completion
//! kind inferred from the text before the cursor. No SQL parser.

/// What the cursor is currently asking for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Context {
    /// After `schema.` or `alias.`: complete tables, views, or columns.
    SchemaQualified(String),
    /// Right after `FROM` or `JOIN`: complete relations.
    Relation,
    /// Anywhere else: keywords, schemas, tables, functions.
    General,
}

/// Scan the statement text before the cursor and classify it.
///
/// Heuristics, deliberately simple: a trailing `prefix.` means qualified
/// completion (schema or alias); the last `FROM`/`JOIN` keyword decides the
/// relation context; aliases come from `FROM/JOIN <relation> [AS] alias`.
pub fn classify(text_before_cursor: &str) -> Context {
    let trimmed = text_before_cursor.trim_end();
    if trimmed.is_empty() {
        return Context::General;
    }

    // Qualified: the last non-space character is `.`, preceded by an identifier.
    if trimmed.ends_with('.') {
        let prefix = trimmed.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
        if let Some(base) = trailing_word(prefix) {
            // `public.` vs `u.`: the caller decides schema vs alias, but
            // the context only needs the base name.
            return Context::SchemaQualified(base.to_owned());
        }
    }

    // Qualified with a partial item after the dot (`u.i`, `public.us`):
    // keep the base so completion can filter columns/relations by the prefix.
    if let Some(word) = trailing_word(trimmed)
        && let Some((base, _partial)) = word.rsplit_once('.')
        && !base.is_empty()
    {
        return Context::SchemaQualified(base.to_owned());
    }

    // Relation context: cursor sits directly after FROM or JOIN, or in the
    // partial relation name being typed there.
    if ends_with_word(trimmed, "FROM") || ends_with_word(trimmed, "JOIN") {
        return Context::Relation;
    }
    if !text_before_cursor.ends_with(char::is_whitespace)
        && let Some(word) = trailing_word(trimmed)
        && !word.contains('.')
    {
        let before = trimmed[..trimmed.len() - word.len()].trim_end();
        if ends_with_word(before, "FROM") || ends_with_word(before, "JOIN") {
            return Context::Relation;
        }
    }

    Context::General
}

fn ends_with_word(text: &str, keyword: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    if !upper.ends_with(keyword) {
        return false;
    }
    let start = text.len() - keyword.len();
    start == 0
        || !text[..start]
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
}

/// Collect `alias -> relation` pairs from FROM/JOIN clauses.
///
/// Recognizes `FROM rel [AS] alias`, `JOIN rel [AS] alias`, and bare
/// `FROM rel` / `JOIN rel` (alias defaults to the relation name).
pub fn aliases(text: &str) -> Vec<(String, String)> {
    let mut map = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // Find FROM / JOIN as whole words.
        if is_word_at(&chars, i, "from") || is_word_at(&chars, i, "join") {
            i += 4; // "from" and "join" are both four characters.
            i = skip_whitespace(&chars, i);
            // Relation: optionally schema-qualified.
            let relation = read_identifier(&chars, &mut i);
            if relation.is_empty() {
                continue;
            }
            i = skip_whitespace(&chars, i);
            let mut alias = relation.rsplit('.').next().unwrap_or(&relation).to_owned();
            if is_word_at(&chars, i, "as") {
                i = skip_whitespace(&chars, i + 2);
                alias = read_identifier(&chars, &mut i);
            } else if let Some(next) = read_plain_identifier(&chars, i) {
                // Bare alias if it is not a keyword.
                if !is_sql_keyword(&next) {
                    alias = next.clone();
                    i = skip_whitespace(&chars, i + next.chars().count());
                }
            }
            // Keep the last alias for a repeated relation name.
            map.retain(|(name, _)| name != &alias);
            map.push((alias, relation));
            continue;
        }
        i += 1;
    }
    map
}

fn trailing_word(text: &str) -> Option<&str> {
    let mut start = text.len();
    let mut found = false;
    for (index, ch) in text.char_indices().rev() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            start = index;
            found = true;
        } else {
            break;
        }
    }
    found.then(|| &text[start..])
}

fn is_word_at(chars: &[char], i: usize, word: &str) -> bool {
    let len = word.chars().count();
    if i + len > chars.len() {
        return false;
    }
    if !chars[i..i + len]
        .iter()
        .zip(word.chars())
        .all(|(left, right)| left.eq_ignore_ascii_case(&right))
    {
        return false;
    }
    let is_ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    let before_ok = i == 0 || !is_ident(chars[i - 1]);
    let after_ok = i + len == chars.len() || !is_ident(chars[i + len]);
    before_ok && after_ok
}

fn skip_whitespace(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn read_identifier(chars: &[char], i: &mut usize) -> String {
    let start = *i;
    let mut out = String::new();
    while *i < chars.len() {
        let ch = chars[*i];
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            out.push(ch);
            *i += 1;
        } else if ch == '"' {
            *i += 1;
            while *i < chars.len() && chars[*i] != '"' {
                out.push(chars[*i]);
                *i += 1;
            }
            *i = (*i + 1).min(chars.len());
        } else {
            break;
        }
    }
    let _ = start;
    out
}

fn read_plain_identifier(chars: &[char], i: usize) -> Option<String> {
    if i >= chars.len() || !chars[i].is_alphabetic() {
        return None;
    }
    let mut out = String::new();
    let mut j = i;
    while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
        out.push(chars[j]);
        j += 1;
    }
    Some(out)
}

fn is_sql_keyword(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "from"
            | "join"
            | "as"
            | "where"
            | "group"
            | "order"
            | "having"
            | "limit"
            | "offset"
            | "on"
            | "using"
            | "and"
            | "or"
            | "union"
            | "inner"
            | "left"
            | "right"
            | "full"
            | "outer"
            | "cross"
            | "natural"
            | "set"
            | "values"
            | "into"
    )
}

#[cfg(test)]
mod tests {
    use super::{Context, aliases, classify};

    #[test]
    fn empty_is_general() {
        assert_eq!(classify(""), Context::General);
        assert_eq!(classify("   \n "), Context::General);
    }

    #[test]
    fn after_from_is_relation() {
        assert_eq!(classify("select * from "), Context::Relation);
        assert_eq!(classify("SELECT * FROM"), Context::Relation);
    }

    #[test]
    fn after_join_is_relation() {
        assert_eq!(classify("a join "), Context::Relation);
    }

    #[test]
    fn typing_partial_relation_name_after_from_is_relation() {
        assert_eq!(classify("select * from use"), Context::Relation);
        assert_eq!(classify("select * from users join ord"), Context::Relation);
        assert_eq!(classify("select * from users "), Context::General);
        assert_eq!(classify("select * fromuser"), Context::General);
    }

    #[test]
    fn trailing_dot_is_qualified() {
        assert_eq!(
            classify("select public."),
            Context::SchemaQualified("public".into())
        );
        assert_eq!(classify("select u."), Context::SchemaQualified("u".into()));
    }

    #[test]
    fn dot_with_partial_prefix_stays_qualified() {
        assert_eq!(classify("select u.i"), Context::SchemaQualified("u".into()));
        assert_eq!(
            classify("select * from public.us"),
            Context::SchemaQualified("public".into())
        );
        assert_eq!(
            classify("select u.id"),
            Context::SchemaQualified("u".into())
        );
        assert_eq!(classify("select id"), Context::General);
    }

    #[test]
    fn simple_from_aliases() {
        let map = aliases("select * from users u join orders o on u.id = o.user_id");
        assert!(map.contains(&("u".to_owned(), "users".to_owned())));
        assert!(map.contains(&("o".to_owned(), "orders".to_owned())));
    }

    #[test]
    fn as_alias() {
        let map = aliases("select * from users as usr");
        assert!(map.contains(&("usr".to_owned(), "users".to_owned())));
    }

    #[test]
    fn aliases_are_case_insensitive_for_keywords() {
        let map = aliases("SELECT * FROM Users U JOIN Orders AS O ON U.id = O.user_id");
        assert!(map.contains(&("U".to_owned(), "Users".to_owned())));
        assert!(map.contains(&("O".to_owned(), "Orders".to_owned())));
    }

    #[test]
    fn join_is_not_parsed_as_alias() {
        let map = aliases("select * from a join b on a.id = b.id");
        assert!(map.contains(&("a".to_owned(), "a".to_owned())));
        assert!(map.contains(&("b".to_owned(), "b".to_owned())));
        assert!(
            !map.iter()
                .any(|(alias, _)| alias.eq_ignore_ascii_case("join"))
        );
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn bare_relation_defaults_to_own_name() {
        let map = aliases("select * from users where id = 1");
        assert!(map.contains(&("users".to_owned(), "users".to_owned())));
    }

    #[test]
    fn keyword_after_relation_is_not_alias() {
        let map = aliases("select * from users where id = 1 order by name");
        assert!(map.contains(&("users".to_owned(), "users".to_owned())));
        assert!(!map.iter().any(|(alias, _)| alias == "where"));
    }

    #[test]
    fn schema_qualified_relation() {
        let map = aliases("select * from public.users");
        assert!(map.contains(&("users".to_owned(), "public.users".to_owned())));
    }

    #[test]
    fn substring_keyword_is_not_from() {
        let map = aliases("select fromage from x");
        assert!(!map.iter().any(|(_, rel)| rel == "fromage"));
        assert!(map.contains(&("x".to_owned(), "x".to_owned())));
    }

    #[test]
    fn last_alias_wins_for_reused_name() {
        let map = aliases("from a x join b x on true");
        assert_eq!(map.iter().filter(|(alias, _)| alias == "x").count(), 1);
        assert!(map.contains(&("x".to_owned(), "b".to_owned())));
    }

    #[test]
    fn unicode_trailing_words_are_sliced_on_char_boundaries() {
        assert_eq!(classify("select 中"), Context::General);
        assert_eq!(
            classify("select 中."),
            Context::SchemaQualified("中".into())
        );
        assert_eq!(classify("select * from 中"), Context::Relation);
    }
}
