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
/// Heuristics, deliberately simple: string literals and comments are ignored,
/// a trailing `prefix.` means qualified completion (schema or alias); the last
/// `FROM`/`JOIN` keyword decides the relation context. If the text ends inside
/// an unterminated string literal or comment, the result is [`Context::General`].
pub fn classify(text_before_cursor: &str) -> Context {
    let scan = lex(text_before_cursor);
    if scan.unterminated || scan.tokens.is_empty() {
        return Context::General;
    }
    let tokens = &scan.tokens;

    // Qualified: trailing `.` or partial identifier after `.` (`u.i`,
    // `public.us`, `"my schema".`).
    if let Some(context) = qualified_context(tokens) {
        return context;
    }

    // Relation context: cursor sits directly after FROM or JOIN, or in the
    // partial relation name being typed there.
    if let Some(last) = tokens.last()
        && last.kind == TokenKind::Word
    {
        if last.text.eq_ignore_ascii_case("from") || last.text.eq_ignore_ascii_case("join") {
            return Context::Relation;
        }
        if !text_before_cursor.ends_with(char::is_whitespace)
            && let Some(previous) = tokens.len().checked_sub(2).and_then(|i| tokens.get(i))
            && previous.kind == TokenKind::Word
            && (previous.text.eq_ignore_ascii_case("from")
                || previous.text.eq_ignore_ascii_case("join"))
        {
            return Context::Relation;
        }
    }

    Context::General
}

/// Collect `alias -> relation` pairs from FROM/JOIN clauses.
///
/// Recognizes `FROM rel [AS] alias`, `JOIN rel [AS] alias`, bare
/// `FROM rel` / `JOIN rel` (alias defaults to the relation name), comma
/// separated FROM lists, and schema-qualified/quoted identifiers.
///
/// Subqueries in FROM/JOIN are skipped as balanced parenthesized groups so
/// their inner relations never leak as outer aliases. A subquery with an alias
/// is recorded as `alias -> ""`; an empty relation yields no columns in the
/// caller, which is safer than suggesting the subquery's inner columns.
pub fn aliases(text: &str) -> Vec<(String, String)> {
    let tokens = lex(text).tokens;
    let mut map = Vec::new();
    let mut i = 0usize;
    let mut depth = 0usize;
    while i < tokens.len() {
        if is_symbol(&tokens[i], '(') {
            depth += 1;
            i += 1;
        } else if is_symbol(&tokens[i], ')') {
            depth = depth.saturating_sub(1);
            i += 1;
        } else if depth == 0 && is_keyword_token(&tokens[i], "from") {
            i += 1;
            loop {
                if !parse_table_ref(&tokens, &mut i, &mut map) {
                    break;
                }
                if tokens.get(i).is_some_and(|token| is_symbol(token, ',')) {
                    i += 1;
                } else {
                    break;
                }
            }
        } else if depth == 0 && is_keyword_token(&tokens[i], "join") {
            i += 1;
            parse_table_ref(&tokens, &mut i, &mut map);
        } else {
            i += 1;
        }
    }
    map
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Word,
    QuotedIdent,
    Number,
    Symbol(char),
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    text: String,
}

struct Scan {
    tokens: Vec<Token>,
    /// True when the text ends inside an unterminated string literal, quoted
    /// identifier, or comment (including a line comment that reaches EOF).
    unterminated: bool,
}

fn lex(text: &str) -> Scan {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut tokens = Vec::new();
    let mut unterminated = false;
    let mut i = 0usize;

    while i < len {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }

        // Line comment.
        if ch == '-' && i + 1 < len && chars[i + 1] == '-' {
            i += 2;
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            if i < len {
                i += 1;
            } else {
                unterminated = true;
            }
            continue;
        }

        // Nested block comment.
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if chars[i] == '/' && i + 1 < len && chars[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && i + 1 < len && chars[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                unterminated = true;
            }
            continue;
        }

        // E'...' / e'...' with backslash escapes and doubled quotes.
        if (ch == 'E' || ch == 'e') && i + 1 < len && chars[i + 1] == '\'' {
            i += 2;
            let mut closed = false;
            while i < len {
                if chars[i] == '\\' {
                    i = (i + 2).min(len);
                } else if chars[i] == '\'' {
                    if i + 1 < len && chars[i + 1] == '\'' {
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            if !closed {
                unterminated = true;
            }
            continue;
        }

        // Single-quoted string literal with doubled-quote escapes.
        if ch == '\'' {
            i += 1;
            let mut closed = false;
            while i < len {
                if chars[i] == '\'' {
                    if i + 1 < len && chars[i + 1] == '\'' {
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            if !closed {
                unterminated = true;
            }
            continue;
        }

        // Double-quoted identifier with doubled-quote escapes.
        if ch == '"' {
            i += 1;
            let mut ident = String::new();
            let mut closed = false;
            while i < len {
                if chars[i] == '"' {
                    if i + 1 < len && chars[i + 1] == '"' {
                        ident.push('"');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    ident.push(chars[i]);
                    i += 1;
                }
            }
            if closed {
                tokens.push(Token {
                    kind: TokenKind::QuotedIdent,
                    text: ident,
                });
            } else {
                unterminated = true;
            }
            continue;
        }

        // Dollar-quoted string literal: $$...$$ or $tag$...$tag$.
        if ch == '$' {
            match scan_dollar_quote(&chars, i) {
                Some(Some(end)) => {
                    i = end;
                    continue;
                }
                Some(None) => {
                    unterminated = true;
                    break;
                }
                None => {}
            }
        }

        // Unquoted identifier or keyword.
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < len && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Word,
                text: chars[start..i].iter().collect(),
            });
            continue;
        }

        // Numeric literal: keep it as a non-identifier token so `1.` is not
        // mistaken for qualified identifier completion.
        if ch.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < len && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Number,
                text: chars[start..i].iter().collect(),
            });
            continue;
        }

        tokens.push(Token {
            kind: TokenKind::Symbol(ch),
            text: ch.to_string(),
        });
        i += 1;
    }

    Scan {
        tokens,
        unterminated,
    }
}

/// Returns `None` if `start` is not a dollar quote; `Some(None)` if a valid
/// opening tag has no closing tag; `Some(Some(end))` with the index just past
/// the closing tag.
fn scan_dollar_quote(chars: &[char], start: usize) -> Option<Option<usize>> {
    let len = chars.len();
    let mut j = start + 1;
    if j < len && (chars[j].is_alphabetic() || chars[j] == '_') {
        j += 1;
        while j < len && (chars[j].is_alphanumeric() || chars[j] == '_') {
            j += 1;
        }
    } else if j < len && chars[j].is_ascii_digit() {
        return None;
    }
    if j >= len || chars[j] != '$' {
        return None;
    }
    let delimiter = &chars[start..=j];
    let mut k = j + 1;
    while k + delimiter.len() <= len {
        if chars[k..k + delimiter.len()] == *delimiter {
            return Some(Some(k + delimiter.len()));
        }
        k += 1;
    }
    Some(None)
}

fn is_ident_token(token: &Token) -> bool {
    matches!(token.kind, TokenKind::Word | TokenKind::QuotedIdent)
}

fn is_word_keyword(token: &Token) -> bool {
    token.kind == TokenKind::Word && is_sql_keyword(&token.text)
}

fn is_keyword_token(token: &Token, keyword: &str) -> bool {
    token.kind == TokenKind::Word && token.text.eq_ignore_ascii_case(keyword)
}

fn is_symbol(token: &Token, symbol: char) -> bool {
    token.kind == TokenKind::Symbol(symbol)
}

fn qualified_context(tokens: &[Token]) -> Option<Context> {
    let last = tokens.last()?;
    let end = match last.kind {
        TokenKind::Symbol('.') => tokens.len().checked_sub(2)?,
        TokenKind::Word | TokenKind::QuotedIdent => {
            if tokens.len() < 3 || tokens[tokens.len() - 2].kind != TokenKind::Symbol('.') {
                return None;
            }
            tokens.len() - 3
        }
        _ => return None,
    };
    let base = tokens.get(end)?;
    if !is_ident_token(base) || is_word_keyword(base) {
        return None;
    }
    let name = collect_qualified_chain(tokens, end)?;
    Some(Context::SchemaQualified(name))
}

fn collect_qualified_chain(tokens: &[Token], end: usize) -> Option<String> {
    if !is_ident_token(tokens.get(end)?) {
        return None;
    }
    let mut parts = vec![tokens[end].text.clone()];
    let mut idx = end;
    while idx >= 2
        && tokens[idx - 1].kind == TokenKind::Symbol('.')
        && is_ident_token(&tokens[idx - 2])
    {
        parts.push(tokens[idx - 2].text.clone());
        idx -= 2;
    }
    parts.reverse();
    Some(parts.join("."))
}

fn parse_table_ref(tokens: &[Token], i: &mut usize, map: &mut Vec<(String, String)>) -> bool {
    let Some(token) = tokens.get(*i) else {
        return false;
    };

    // Parenthesized subquery (or parenthesized join): skip the balanced group
    // so inner FROM/JOIN relations never leak into the outer alias map.
    if is_symbol(token, '(') {
        let mut depth = 0usize;
        while let Some(token) = tokens.get(*i) {
            if is_symbol(token, '(') {
                depth += 1;
                *i += 1;
            } else if is_symbol(token, ')') {
                depth = depth.saturating_sub(1);
                *i += 1;
                if depth == 0 {
                    break;
                }
            } else {
                *i += 1;
            }
        }
        if let Some(alias) = parse_alias(tokens, i) {
            insert_alias(map, alias, String::new());
        }
        return true;
    }

    let Some((relation, default_alias)) = parse_relation(tokens, i) else {
        return false;
    };
    // `FROM public.` is a schema-qualified reference still being typed, not a
    // relation named `public` with a default alias.
    if tokens.get(*i).is_some_and(|token| is_symbol(token, '.')) {
        return false;
    }
    let alias = parse_alias(tokens, i).unwrap_or(default_alias);
    insert_alias(map, alias, relation);
    true
}

fn parse_relation(tokens: &[Token], i: &mut usize) -> Option<(String, String)> {
    let first = tokens.get(*i)?;
    if !is_ident_token(first) || is_word_keyword(first) {
        return None;
    }
    let mut parts = vec![first.text.clone()];
    *i += 1;
    while *i + 1 < tokens.len() && is_symbol(&tokens[*i], '.') && is_ident_token(&tokens[*i + 1]) {
        let part = &tokens[*i + 1];
        if part.kind == TokenKind::Word && is_sql_keyword(&part.text) {
            break;
        }
        parts.push(part.text.clone());
        *i += 2;
    }
    let alias = parts.last().cloned().unwrap_or_default();
    Some((parts.join("."), alias))
}

fn parse_alias(tokens: &[Token], i: &mut usize) -> Option<String> {
    let mut j = *i;
    if let Some(token) = tokens.get(j)
        && is_keyword_token(token, "as")
    {
        j += 1;
        let alias = tokens.get(j)?;
        if !is_ident_token(alias) {
            return None;
        }
        *i = j + 1;
        return Some(alias.text.clone());
    }
    let token = tokens.get(j)?;
    if !is_ident_token(token) || is_word_keyword(token) {
        return None;
    }
    let alias = token.text.clone();
    *i = j + 1;
    Some(alias)
}

fn insert_alias(map: &mut Vec<(String, String)>, alias: String, relation: String) {
    // Keep the last alias for a repeated alias name.
    map.retain(|(name, _)| name != &alias);
    map.push((alias, relation));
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
            | "fetch"
            | "for"
            | "window"
            | "on"
            | "using"
            | "and"
            | "or"
            | "union"
            | "intersect"
            | "except"
            | "inner"
            | "left"
            | "right"
            | "full"
            | "outer"
            | "cross"
            | "natural"
            | "lateral"
            | "only"
            | "tablesample"
            | "set"
            | "values"
            | "into"
            | "returning"
            | "when"
            | "then"
            | "else"
            | "end"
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

    #[test]
    fn string_literals_are_ignored_for_classification() {
        assert_eq!(
            classify("select * from users where name = 'from '"),
            Context::General
        );
        assert_eq!(
            classify("select * from users where name = 'it''s from '"),
            Context::General
        );
        assert_eq!(
            classify("select * from users where name = 'unterminated"),
            Context::General
        );
        assert_eq!(
            classify("select * from users where name = 'from ''"),
            Context::General
        );
    }

    #[test]
    fn e_strings_are_ignored_for_classification_and_aliases() {
        assert_eq!(
            classify(r"select * from users where name = E'abc\' from '"),
            Context::General
        );
        assert_eq!(
            classify(r"select * from users where name = E'unterminated"),
            Context::General
        );
        assert_eq!(
            classify(r"select * from users where name = e'it\'s from ' join "),
            Context::Relation
        );
        let map = aliases(r"select * from users u where name = E'it\'s from fake f'");
        assert_eq!(map, vec![("u".to_owned(), "users".to_owned())]);
    }

    #[test]
    fn string_literals_are_ignored_for_aliases() {
        let map = aliases(
            "select * from users u where name = 'from fake f join bad b' and x = 'it''s from nope'",
        );
        assert_eq!(map, vec![("u".to_owned(), "users".to_owned())]);
    }

    #[test]
    fn dollar_quoted_strings_are_ignored() {
        let map = aliases(
            "select $tag$ from fake f join bad b $tag$ from users u \
             where body = $$ join nope n $$",
        );
        assert_eq!(map, vec![("u".to_owned(), "users".to_owned())]);
        assert_eq!(
            classify("select * from users where body = $tag$ from nope"),
            Context::General
        );
        assert_eq!(
            classify("select * from users where body = $$ from nope"),
            Context::General
        );
        assert_eq!(
            classify("select * from users where body = $tag$ select * from $$ $tag$ join "),
            Context::Relation
        );
        // Not a dollar quote: `$1` is a parameter.
        assert_eq!(
            classify("select * from users where id = $1"),
            Context::General
        );
    }

    #[test]
    fn line_comments_are_ignored() {
        let map =
            aliases("select * from users u -- join fake f\n join orders o on u.id = o.user_id");
        assert!(map.contains(&("u".to_owned(), "users".to_owned())));
        assert!(map.contains(&("o".to_owned(), "orders".to_owned())));
        assert!(!map.iter().any(|(alias, _)| alias == "fake" || alias == "f"));
        assert_eq!(map.len(), 2);

        assert_eq!(classify("select * from -- comment"), Context::General);
        assert_eq!(classify("select * from users -- comment"), Context::General);
        assert_eq!(classify("select * from -- comment\n"), Context::Relation);
        assert_eq!(classify("select * from -- comment\nus"), Context::Relation);
    }

    #[test]
    fn nested_block_comments_are_ignored() {
        let map = aliases(
            "select * from users u /* from fake f /* nested join bad */ still comment */ \
             join orders o on u.id = o.user_id",
        );
        assert!(map.contains(&("u".to_owned(), "users".to_owned())));
        assert!(map.contains(&("o".to_owned(), "orders".to_owned())));
        assert_eq!(map.len(), 2);

        assert_eq!(classify("select * from /* unterminated"), Context::General);
        assert_eq!(
            classify("select * from /* nested /* inner */ still open"),
            Context::General
        );
        assert_eq!(classify("select * from /* comment */ "), Context::Relation);
    }

    #[test]
    fn double_quoted_identifiers_are_not_keywords() {
        assert_eq!(classify("select \"from\""), Context::General);
        let map = aliases("select * from \"from\" f");
        assert_eq!(map, vec![("f".to_owned(), "from".to_owned())]);
        let map = aliases("select * from users as \"where\"");
        assert_eq!(map, vec![("where".to_owned(), "users".to_owned())]);
    }

    #[test]
    fn join_variants_classify_as_relation() {
        for join in [
            "join ",
            "inner join ",
            "left join ",
            "left outer join ",
            "right join ",
            "right outer join ",
            "full join ",
            "full outer join ",
            "cross join ",
            "natural join ",
            "natural left join ",
            "natural right outer join ",
            "natural full outer join ",
        ] {
            let text = format!("select * from a {join}");
            assert_eq!(classify(&text), Context::Relation, "{join}");
            let partial = format!("select * from a {join}us");
            assert_eq!(classify(&partial), Context::Relation, "{join} partial");
        }
        assert_eq!(classify("select * from a inner jo"), Context::General);
        assert_eq!(classify("select * from a left "), Context::General);
    }

    #[test]
    fn join_variants_do_not_create_keyword_aliases() {
        for join in [
            "join",
            "inner join",
            "left join",
            "left outer join",
            "right join",
            "right outer join",
            "full join",
            "full outer join",
            "cross join",
            "natural join",
            "natural left join",
            "natural right outer join",
        ] {
            let sql = format!("select * from a {join} b on a.id = b.id where a.x = 1");
            let map = aliases(&sql);
            assert_eq!(map.len(), 2, "{join}: {map:?}");
            assert!(map.contains(&("a".to_owned(), "a".to_owned())), "{join}");
            assert!(map.contains(&("b".to_owned(), "b".to_owned())), "{join}");
            for keyword in [
                "inner", "left", "right", "full", "outer", "cross", "natural", "j",
            ] {
                assert!(
                    !map.iter()
                        .any(|(alias, _)| alias.eq_ignore_ascii_case(keyword)),
                    "{join}: unexpected alias {keyword}"
                );
            }
        }
    }

    #[test]
    fn comma_separated_from_relations() {
        let map = aliases("select * from users u, orders o where u.id = o.user_id");
        assert!(map.contains(&("u".to_owned(), "users".to_owned())));
        assert!(map.contains(&("o".to_owned(), "orders".to_owned())));

        let map = aliases("select * from users, orders, items i");
        assert!(map.contains(&("users".to_owned(), "users".to_owned())));
        assert!(map.contains(&("orders".to_owned(), "orders".to_owned())));
        assert!(map.contains(&("i".to_owned(), "items".to_owned())));

        let map = aliases("from public.users u, sales.orders as o join public.items i on true");
        assert!(map.contains(&("u".to_owned(), "public.users".to_owned())));
        assert!(map.contains(&("o".to_owned(), "sales.orders".to_owned())));
        assert!(map.contains(&("i".to_owned(), "public.items".to_owned())));
    }

    #[test]
    fn quoted_identifiers_in_relations_and_aliases() {
        let map = aliases(r#"select * from "my schema"."users" u"#);
        assert_eq!(map, vec![("u".to_owned(), "my schema.users".to_owned())]);

        let map = aliases(r#"select * from "Users" as "U""#);
        assert_eq!(map, vec![("U".to_owned(), "Users".to_owned())]);

        let map = aliases(r#"select * from "my schema".orders as o, public."Items" "I""#);
        assert!(map.contains(&("o".to_owned(), "my schema.orders".to_owned())));
        assert!(map.contains(&("I".to_owned(), "public.Items".to_owned())));

        let map = aliases(r#"select * from public."We""ird" w"#);
        assert_eq!(map, vec![("w".to_owned(), r#"public.We"ird"#.to_owned())]);
    }

    #[test]
    fn quoted_qualified_completion_context() {
        assert_eq!(
            classify(r#"select "my schema"."#),
            Context::SchemaQualified("my schema".into())
        );
        assert_eq!(
            classify(r#"select "u".i"#),
            Context::SchemaQualified("u".into())
        );
        assert_eq!(
            classify(r#"select * from "my schema".us"#),
            Context::SchemaQualified("my schema".into())
        );
        assert_eq!(classify(r#"select "unterminated"#), Context::General);
        assert_eq!(classify("select 1."), Context::General);
    }

    #[test]
    fn subqueries_do_not_leak_inner_relations() {
        let map =
            aliases("select * from (select * from users u where u.active) sub where sub.id = 1");
        assert_eq!(map, vec![("sub".to_owned(), String::new())]);

        let map = aliases("select * from (select * from users) as sub join orders o on true");
        assert_eq!(
            map,
            vec![
                ("sub".to_owned(), String::new()),
                ("o".to_owned(), "orders".to_owned())
            ]
        );

        // Unaliased subquery contributes nothing.
        let map = aliases("select * from (select * from users u) join orders o on true");
        assert_eq!(map, vec![("o".to_owned(), "orders".to_owned())]);
    }

    #[test]
    fn nested_subqueries_and_parens_are_balanced() {
        let map = aliases(
            "select * from (select * from (select * from a) x join b y on true) sub \
             join c z on true",
        );
        assert_eq!(
            map,
            vec![
                ("sub".to_owned(), String::new()),
                ("z".to_owned(), "c".to_owned())
            ]
        );

        // Parens inside strings and comments do not unbalance the skip.
        let map = aliases(
            "select * from (select * from t where s = ')' /* ) */ and ok) sub \
             join orders o on true",
        );
        assert_eq!(
            map,
            vec![
                ("sub".to_owned(), String::new()),
                ("o".to_owned(), "orders".to_owned())
            ]
        );

        // Subquery in JOIN.
        let map = aliases("select * from a x join (select * from b) s on true");
        assert_eq!(
            map,
            vec![
                ("x".to_owned(), "a".to_owned()),
                ("s".to_owned(), String::new())
            ]
        );
    }

    #[test]
    fn subqueries_in_where_do_not_leak_aliases() {
        let map = aliases(
            "select * from users u where exists (select 1 from orders o where o.user_id = u.id)",
        );
        assert_eq!(map, vec![("u".to_owned(), "users".to_owned())]);
    }

    #[test]
    fn comma_list_with_subquery() {
        let map =
            aliases("select * from users u, (select * from orders) sub, public.items i where true");
        assert_eq!(
            map,
            vec![
                ("u".to_owned(), "users".to_owned()),
                ("sub".to_owned(), String::new()),
                ("i".to_owned(), "public.items".to_owned())
            ]
        );
    }
}
