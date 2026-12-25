use crate::theme::Theme;
use pgx_edit::{
    buffer::{Buffer, char_display_width},
    editor::EditorState,
    highlight::TokenKind,
    mode::Mode,
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

/// Border color for the editor block: highlighted in interactive insert mode.
pub fn border_color(state: &EditorState, theme: &Theme, focused: bool) -> ratatui::style::Color {
    if !focused {
        theme.border()
    } else if state.mode == Mode::Insert {
        theme.highlight()
    } else {
        theme.accent()
    }
}

/// Render the editor with line numbers, selection, cursor, and SQL highlighting.
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &EditorState,
    theme: &Theme,
    error_pos: Option<usize>,
    focused: bool,
) {
    let border = border_color(state, theme, focused);
    let mut title = if state.left_col > 0 && !state.wrap {
        format!("editor · col {}", state.left_col + 1)
    } else {
        "editor".to_owned()
    };
    if state.wrap {
        title.push_str(" · wrap");
    }
    if state.show_whitespace {
        title.push_str(" · ws");
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(theme.border_type())
        .title(title)
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    frame.render_widget(block, area);

    let inner = Block::default().borders(Borders::ALL).inner(area);
    let tokens = state.highlighted_tokens();

    let (sel_start, sel_end) = state.selection.range();
    let head = state.selection.head();
    let head_line = state.buffer.line_of(head);
    let visible = inner.height as usize;
    let left = if state.wrap { 0 } else { state.left_col };
    let gutter = gutter_width(state.buffer.line_count());
    let text_w = (inner.width as usize).saturating_sub(gutter).max(1);
    let pair = pair_indices(&state.buffer, head);
    let mut lines = Vec::with_capacity(visible);
    let mut cursor_cell: Option<(usize, usize)> = None;

    if state.wrap {
        'lines_loop: for line in state.scroll..state.buffer.line_count() {
            if lines.len() >= visible {
                break;
            }
            let start = state.buffer.line_start(line);
            let end = state.buffer.line_end(line);
            let chars: Vec<char> = state.buffer.slice(start, end).chars().collect();
            let line_style = if line == head_line {
                Style::new().fg(theme.foreground())
            } else {
                Style::new().fg(theme.muted())
            };
            let mut spans = vec![Span::styled(
                format!("{:>width$} ", line + 1, width = gutter - 1),
                line_style,
            )];
            let mut visual = 0usize;
            let mut row_visual = 0usize;
            for (column, ch) in chars.iter().enumerate() {
                let index = start + column;
                let width = char_display_width(*ch, visual);
                visual += width;
                if row_visual > 0 && row_visual + width > text_w {
                    lines.push(Line::from(std::mem::take(&mut spans)));
                    if lines.len() >= visible {
                        break 'lines_loop;
                    }
                    spans.push(Span::styled(
                        format!("{:>width$} ", "↪", width = gutter - 1),
                        line_style,
                    ));
                    row_visual = 0;
                }
                if focused && index == head && state.mode == Mode::Insert {
                    cursor_cell = Some((lines.len(), gutter + row_visual));
                }
                let kind = token_kind_at(&tokens, index);
                let mut style = token_style(kind, theme);
                if pair.contains(&index) {
                    style = style.fg(theme.highlight()).add_modifier(Modifier::BOLD);
                }
                if index >= sel_start && index < sel_end {
                    style = style.bg(theme.accent()).fg(theme.on_accent());
                }
                if error_pos == Some(index) {
                    style = style.fg(theme.error()).underlined();
                }
                if index == head && state.mode != Mode::Insert {
                    style = style
                        .bg(theme.accent())
                        .fg(theme.on_accent())
                        .add_modifier(Modifier::BOLD);
                }
                spans.push(Span::styled(
                    display_glyph(*ch, width, state.show_whitespace),
                    style,
                ));
                row_visual += width;
            }
            if head == end && line == head_line {
                if state.mode == Mode::Insert {
                    if row_visual >= text_w {
                        lines.push(Line::from(std::mem::take(&mut spans)));
                        if lines.len() >= visible {
                            break 'lines_loop;
                        }
                        spans.push(Span::styled(
                            format!("{:>width$} ", "↪", width = gutter - 1),
                            line_style,
                        ));
                        row_visual = 0;
                    }
                    if focused {
                        cursor_cell = Some((lines.len(), gutter + row_visual));
                        spans.push(Span::styled(
                            " ",
                            Style::new()
                                .fg(theme.accent())
                                .add_modifier(Modifier::UNDERLINED),
                        ));
                    }
                } else {
                    if row_visual >= text_w {
                        lines.push(Line::from(std::mem::take(&mut spans)));
                        if lines.len() >= visible {
                            break 'lines_loop;
                        }
                        spans.push(Span::styled(
                            format!("{:>width$} ", "↪", width = gutter - 1),
                            line_style,
                        ));
                    }
                    spans.push(Span::styled(
                        " ",
                        Style::new().bg(theme.accent()).fg(theme.on_accent()),
                    ));
                }
            }
            lines.push(Line::from(spans));
        }
        frame.render_widget(Paragraph::new(lines), inner);
        if let Some((row, col)) = cursor_cell
            && row < visible
        {
            let x = inner.x as usize + col;
            let y = inner.y as usize + row;
            if x < usize::from(inner.x + inner.width) && y < usize::from(inner.y + inner.height) {
                frame.set_cursor_position((x as u16, y as u16));
            }
        }
        return;
    }

    for line in state.scroll..(state.scroll + visible).min(state.buffer.line_count()) {
        let start = state.buffer.line_start(line);
        let end = state.buffer.line_end(line);
        let chars: Vec<char> = state.buffer.slice(start, end).chars().collect();
        let line_style = if line == head_line {
            Style::new().fg(theme.foreground())
        } else {
            Style::new().fg(theme.muted())
        };
        let mut spans = vec![Span::styled(
            format!("{:>width$} ", line + 1, width = gutter - 1),
            line_style,
        )];
        let mut visual = 0usize;

        for (column, ch) in chars.iter().enumerate() {
            let index = start + column;
            let width = char_display_width(*ch, visual);
            let char_start = visual;
            visual += width;
            if visual <= left {
                continue;
            }
            if char_start >= left + text_w {
                break;
            }
            if char_start < left {
                // Wide character clipped by the left edge: pad with spaces.
                spans.push(Span::raw(" ".repeat(visual - left)));
                continue;
            }
            let kind = token_kind_at(&tokens, index);

            let mut style = token_style(kind, theme);
            if pair.contains(&index) {
                style = style.fg(theme.highlight()).add_modifier(Modifier::BOLD);
            }
            if index >= sel_start && index < sel_end {
                style = style.bg(theme.accent()).fg(theme.on_accent());
            }
            if error_pos == Some(index) {
                style = style.fg(theme.error()).underlined();
            }
            if index == head && state.mode != Mode::Insert {
                style = style
                    .bg(theme.accent())
                    .fg(theme.on_accent())
                    .add_modifier(Modifier::BOLD);
            }
            spans.push(Span::styled(
                display_glyph(*ch, width, state.show_whitespace),
                style,
            ));
        }

        if head == end && line == head_line && visual >= left && visual < left + text_w {
            if state.mode == Mode::Insert {
                if focused {
                    spans.push(Span::styled(
                        " ",
                        Style::new()
                            .fg(theme.accent())
                            .add_modifier(Modifier::UNDERLINED),
                    ));
                }
            } else {
                spans.push(Span::styled(
                    " ",
                    Style::new().bg(theme.accent()).fg(theme.on_accent()),
                ));
            }
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
    let content_w = state.content_width();
    crate::scroll::render_horizontal(frame, area, left, text_w, content_w, theme);
    if focused
        && state.mode == Mode::Insert
        && head_line >= state.scroll
        && head_line < state.scroll + visible
    {
        let head_visual = state.buffer.visual_column(head);
        if head_visual >= left && head_visual < left + text_w {
            let x = inner.x as usize + gutter + (head_visual - left);
            let y = inner.y as usize + (head_line - state.scroll);
            if x < usize::from(inner.x + inner.width) && y < usize::from(inner.y + inner.height) {
                frame.set_cursor_position((x as u16, y as u16));
            }
        }
    }
}

fn display_glyph(ch: char, width: usize, show_whitespace: bool) -> String {
    match ch {
        '\t' if show_whitespace => format!("→{}", " ".repeat(width.saturating_sub(1))),
        '\t' => " ".repeat(width),
        ' ' if show_whitespace => "·".to_owned(),
        other => other.to_string(),
    }
}

fn token_kind_at(tokens: &[(usize, usize, TokenKind)], index: usize) -> TokenKind {
    let position = tokens.partition_point(|(start, _, _)| *start <= index);
    if position == 0 {
        return TokenKind::Identifier;
    }
    let (start, end, kind) = tokens[position - 1];
    if index >= start && index < end {
        kind
    } else {
        TokenKind::Identifier
    }
}

/// Character indices of a bracket/quote pair touching the cursor.
fn pair_indices(buffer: &Buffer, head: usize) -> Vec<usize> {
    for index in [head.saturating_sub(1), head] {
        if index >= buffer.len_chars() {
            continue;
        }
        if let Some(mate) = match_pair(buffer, index) {
            return vec![index, mate];
        }
    }
    Vec::new()
}

fn match_pair(buffer: &Buffer, index: usize) -> Option<usize> {
    let ch = buffer.char_at(index)?;
    let len = buffer.len_chars();
    let pairs = [('(', ')'), ('[', ']'), ('{', '}')];
    for (open, close) in pairs {
        if ch == open {
            let mut depth = 0usize;
            for offset in index..len {
                let candidate = buffer.char_at(offset)?;
                if candidate == open {
                    depth += 1;
                } else if candidate == close {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(offset);
                    }
                }
            }
            return None;
        }
        if ch == close {
            let mut depth = 0usize;
            for offset in (0..=index).rev() {
                let candidate = buffer.char_at(offset)?;
                if candidate == close {
                    depth += 1;
                } else if candidate == open {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(offset);
                    }
                }
            }
            return None;
        }
    }
    if ch == '\'' || ch == '"' {
        let quote = ch;
        let mut i = index + 1;
        while i < len {
            if buffer.char_at(i) == Some('\\') {
                i += 2;
                continue;
            }
            if buffer.char_at(i) == Some(quote) {
                if buffer.char_at(i + 1) == Some(quote) {
                    i += 2;
                    continue;
                }
                return Some(i);
            }
            i += 1;
        }
        let mut i = index;
        while i > 0 {
            i -= 1;
            if buffer.char_at(i) == Some('\\') {
                if i > 0 {
                    i = i.saturating_sub(1);
                }
                continue;
            }
            if buffer.char_at(i) == Some(quote) {
                return Some(i);
            }
        }
    }
    None
}

fn token_style(kind: TokenKind, theme: &Theme) -> Style {
    let color = match kind {
        TokenKind::Keyword => theme.keyword(),
        TokenKind::String => theme.string(),
        TokenKind::Number => theme.number(),
        TokenKind::Comment => theme.comment(),
        TokenKind::Function => theme.function(),
        TokenKind::Identifier => theme.foreground(),
        TokenKind::Punctuation | TokenKind::Whitespace => theme.muted(),
    };
    Style::new().fg(color)
}

/// Map a terminal cell inside the editor pane to a character index.
pub fn char_at_point(state: &EditorState, area: Rect, x: u16, y: u16, scroll: usize) -> usize {
    let inner = Block::default().borders(Borders::ALL).inner(area);
    if x < inner.x || y < inner.y || x >= inner.x + inner.width || y >= inner.y + inner.height {
        return state.selection.head();
    }
    let gutter = gutter_width(state.buffer.line_count());
    let column = usize::from(x - inner.x).saturating_sub(gutter);
    if state.wrap {
        let text_w = usize::from(inner.width).saturating_sub(gutter).max(1);
        let target_row = (y - inner.y) as usize;
        let mut row = 0usize;
        for line in scroll..state.buffer.line_count() {
            let start = state.buffer.line_start(line);
            let end = state.buffer.line_end(line);
            let chars: Vec<char> = state.buffer.slice(start, end).chars().collect();
            let mut visual = 0usize;
            let mut row_visual = 0usize;
            let mut row_start = 0usize;
            for (index, ch) in chars.iter().enumerate() {
                let width = char_display_width(*ch, visual);
                if row_visual > 0 && row_visual + width > text_w {
                    if row == target_row {
                        return wrapped_index(&chars, start, row_start, index, column);
                    }
                    row += 1;
                    row_start = index;
                    row_visual = 0;
                    if row > target_row {
                        return start;
                    }
                }
                visual += width;
                row_visual += width;
            }
            if row == target_row {
                return wrapped_index(&chars, start, row_start, chars.len(), column);
            }
            row += 1;
            if row > target_row {
                return start;
            }
        }
        return state.buffer.len_chars();
    }
    let line = scroll + (y - inner.y) as usize;
    if line >= state.buffer.line_count() {
        return state.buffer.len_chars();
    }
    let target = state.left_col + column;
    state.buffer.char_at_visual_column(line, target)
}

fn wrapped_index(chars: &[char], line_start: usize, from: usize, to: usize, cell: usize) -> usize {
    let mut used = 0usize;
    for (offset, ch) in chars[from..to].iter().enumerate() {
        let width = char_display_width(*ch, used);
        if used + width > cell {
            return line_start + from + offset;
        }
        used += width;
    }
    line_start + to
}

/// Width in cells of the line-number gutter (at least three digits + space).
pub fn gutter_width(line_count: usize) -> usize {
    line_count.max(1).to_string().len().max(3) + 1
}

#[allow(clippy::too_many_arguments)]
pub fn render_search_prompt_state(
    frame: &mut Frame<'_>,
    area: Rect,
    pattern: &str,
    replacement: &str,
    replacing: bool,
    regex: bool,
    theme: &Theme,
) {
    let title = if replacing { "replace" } else { "search" };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(theme.border_type())
        .title(if regex {
            format!("{title} · regex")
        } else {
            title.to_owned()
        })
        .border_style(Style::new().fg(theme.accent()))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    let raw = if replacing {
        format!("/{pattern}/→{replacement}▌")
    } else {
        format!("/{pattern}▌")
    };
    let inner_w = usize::from(area.width.saturating_sub(2)).max(1);
    let text = if unicode_width::UnicodeWidthStr::width(raw.as_str()) <= inner_w {
        raw
    } else {
        let budget = inner_w.saturating_sub(1);
        let chars: Vec<char> = raw.chars().collect();
        let mut used = 0usize;
        let mut start = chars.len();
        while start > 0 {
            let width = unicode_width::UnicodeWidthChar::width(chars[start - 1]).unwrap_or(0);
            if used + width > budget {
                break;
            }
            used += width;
            start -= 1;
        }
        let mut out = String::from("…");
        out.extend(chars[start..].iter());
        out
    };
    frame.render_widget(ratatui::widgets::Clear, area);
    frame.render_widget(Paragraph::new(text).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::{char_at_point, gutter_width, render};
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_edit::{editor::EditorState, mode::Mode, selection::Selection};
    use ratatui::{
        Terminal,
        backend::{Backend, TestBackend},
        buffer::Buffer,
        layout::Rect,
        style::Modifier,
    };
    use std::time::{Duration, Instant};

    fn render_terminal(state: &EditorState, width: u16, height: u16) -> Terminal<TestBackend> {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("test backend");
        terminal
            .draw(|frame| render(frame, frame.area(), state, &Theme::default(), None, true))
            .expect("draw");
        terminal
    }

    fn render_buffer(state: &EditorState, width: u16, height: u16) -> Buffer {
        render_terminal(state, width, height)
            .backend()
            .buffer()
            .clone()
    }

    #[test]
    fn repeated_large_buffer_renders_reuse_cached_highlighting() {
        let text = "select id, name from users where active = true;\n".repeat(2000);
        let state = EditorState::new(&text);
        let started = Instant::now();
        for _ in 0..20 {
            let rendered = render_to_string(120, 40, |frame| {
                render(frame, frame.area(), &state, &Theme::default(), None, true);
            });
            assert!(rendered.contains("select"));
        }
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "20 renders took {elapsed:?}"
        );
    }

    #[test]
    fn gutter_expands_for_four_digit_lines() {
        assert_eq!(gutter_width(1), 4);
        assert_eq!(gutter_width(999), 4);
        assert_eq!(gutter_width(1000), 5);
        assert_eq!(gutter_width(10000), 6);

        let text = (1..=1000)
            .map(|i| format!("line{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut state = EditorState::new(&text);
        state.scroll = 999;
        let rendered = render_to_string(30, 4, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), None, true);
        });
        assert!(rendered.contains("1000 line1000"), "rendered:\n{rendered}");

        let area = Rect::new(0, 0, 30, 4);
        let start = state.buffer.line_start(999);
        let hit = char_at_point(&state, area, 1 + 5 + 2, 1, 999);
        assert_eq!(hit, start + 2);
    }

    #[test]
    fn tabs_render_as_spaces_to_next_stop() {
        let mut state = EditorState::new("a\tb\nab\tc");
        state.set_selection(Selection::point(0));
        let rendered = render_to_string(30, 5, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), None, true);
        });
        assert!(rendered.contains("a   b"), "rendered:\n{rendered}");
        assert!(rendered.contains("ab  c"), "rendered:\n{rendered}");

        let area = Rect::new(0, 0, 30, 5);
        let start = state.buffer.line_start(1);
        assert_eq!(char_at_point(&state, area, 1 + 4 + 4, 2, 0), start + 3);
    }

    #[test]
    fn editing_mode_uses_distinct_border_color() {
        let theme = Theme::default();
        let mut state = EditorState::new("select 1");
        assert_eq!(super::border_color(&state, &theme, true), theme.accent());
        assert_eq!(super::border_color(&state, &theme, false), theme.border());
        state.set_mode(Mode::Insert);
        assert_eq!(super::border_color(&state, &theme, true), theme.highlight());
        assert_ne!(theme.highlight(), theme.accent());
        assert_eq!(super::border_color(&state, &theme, false), theme.border());
        let buffer = render_buffer(&state, 20, 4);
        assert_eq!(buffer[(0, 0)].fg, theme.highlight());
    }

    #[test]
    fn insert_mode_cursor_marks_insertion_point_not_char_block() {
        let mut state = EditorState::new("abc");
        state.set_selection(Selection::point(1));
        state.set_mode(Mode::Insert);
        let mut terminal = render_terminal(&state, 20, 4);
        let buffer = terminal.backend().buffer().clone();
        let cursor_cell = &buffer[(1 + 4 + 1, 1)];
        assert_eq!(cursor_cell.symbol(), "b");
        assert_ne!(cursor_cell.bg, Theme::default().accent());
        assert!(!cursor_cell.modifier.contains(Modifier::UNDERLINED));
        let position = terminal
            .backend_mut()
            .get_cursor_position()
            .expect("cursor");
        assert_eq!((position.x, position.y), (6, 1));

        state.set_mode(Mode::Normal);
        let normal = render_buffer(&state, 20, 4);
        let normal_cell = &normal[(1 + 4 + 1, 1)];
        assert_eq!(normal_cell.symbol(), "b");
        assert_eq!(normal_cell.bg, Theme::default().accent());
    }

    #[test]
    fn whitespace_wrap_and_pair_matching_render() {
        let mut state = EditorState::new("select a, (b + c), d from t");
        state.show_whitespace = true;
        state.set_selection(Selection::point(10));
        let rendered = render_to_string(50, 5, |frame| {
            render(frame, frame.area(), &state, &Theme::default(), None, true);
        });
        assert!(rendered.contains("editor · ws"), "{rendered}");
        assert!(rendered.contains('·'), "{rendered}");
        let chars = pgx_edit::buffer::Buffer::new("select (a [b] {c}) 'x' \"y\"");
        assert_eq!(super::pair_indices(&chars, 7), vec![7, 17]);
        let quote = pgx_edit::buffer::Buffer::new("select 'abc' from t");
        assert_eq!(super::pair_indices(&quote, 7), vec![7, 11]);

        let mut wrapped = EditorState::new(&"select col, ".repeat(8));
        wrapped.wrap = true;
        let rendered = render_to_string(30, 8, |frame| {
            render(frame, frame.area(), &wrapped, &Theme::default(), None, true);
        });
        assert!(rendered.contains("editor · wrap"), "{rendered}");
        assert!(rendered.contains('↪'), "{rendered}");
    }

    #[test]
    fn search_prompt_shows_replace_and_regex_mode() {
        let rendered = render_to_string(40, 3, |frame| {
            super::render_search_prompt_state(
                frame,
                frame.area(),
                "f.o",
                "bar",
                true,
                true,
                &Theme::default(),
            );
        });
        assert!(rendered.contains("replace · regex"), "{rendered}");
        assert!(rendered.contains("/f.o/→bar"), "{rendered}");
    }

    #[test]
    fn search_prompt_clears_background_and_scrolls_to_cursor() {
        let rendered = render_to_string(20, 3, |frame| {
            frame.render_widget(
                ratatui::widgets::Paragraph::new("XXXXXXXXXXXXXXXXXXXX"),
                frame.area(),
            );
            super::render_search_prompt_state(
                frame,
                frame.area(),
                "abcdefghijklmnopqrstuvwxyz",
                "",
                false,
                false,
                &Theme::default(),
            );
        });
        assert!(!rendered.contains("XXXX"), "{rendered}");
        assert!(rendered.contains('…'), "{rendered}");
        assert!(rendered.contains('▌'), "{rendered}");
    }

    #[test]
    fn insert_mode_eol_shows_caret_without_block() {
        let mut state = EditorState::new("abc");
        state.set_selection(Selection::point(3));
        state.set_mode(Mode::Insert);
        let mut terminal = render_terminal(&state, 20, 4);
        let buffer = terminal.backend().buffer().clone();
        let cue = &buffer[(1 + 4 + 3, 1)];
        assert_eq!(cue.symbol(), " ");
        assert!(cue.modifier.contains(Modifier::UNDERLINED));
        assert_ne!(cue.bg, Theme::default().accent());
        let position = terminal
            .backend_mut()
            .get_cursor_position()
            .expect("cursor");
        assert_eq!((position.x, position.y), (8, 1));
    }
}
