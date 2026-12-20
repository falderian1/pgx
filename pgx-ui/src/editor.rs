use crate::theme::Theme;
use pgx_edit::{
    buffer::char_display_width,
    editor::EditorState,
    highlight::{TokenKind, lex},
    mode::Mode,
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

/// Render the editor with line numbers, selection, cursor, and SQL highlighting.
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &EditorState,
    theme: &Theme,
    error_pos: Option<usize>,
    focused: bool,
) {
    let border = if focused {
        theme.accent()
    } else {
        theme.border()
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .title("editor")
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    frame.render_widget(block, area);

    let inner = Block::default().borders(Borders::ALL).inner(area);
    let text = state.buffer.text();
    let tokens: Vec<(usize, usize, TokenKind)> = lex(&text)
        .into_iter()
        .map(|token| {
            (
                text[..token.start].chars().count(),
                text[..token.end].chars().count(),
                token.kind,
            )
        })
        .collect();

    let (sel_start, sel_end) = state.selection.range();
    let head = state.selection.head();
    let head_line = state.buffer.line_of(head);
    let visible = inner.height as usize;
    let left = state.left_col;
    let gutter = gutter_width(state.buffer.line_count());
    let text_w = (inner.width as usize).saturating_sub(gutter).max(1);
    let mut lines = Vec::with_capacity(visible);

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
            let kind = tokens
                .iter()
                .find(|(from, to, _)| index >= *from && index < *to)
                .map(|(_, _, kind)| *kind)
                .unwrap_or(TokenKind::Identifier);

            let mut style = token_style(kind, theme);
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
            let glyph = if *ch == '\t' {
                " ".repeat(width)
            } else {
                ch.to_string()
            };
            spans.push(Span::styled(glyph, style));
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
    if focused && state.mode == Mode::Insert {
        let head_visual = state.buffer.visual_column(head);
        if head_line >= state.scroll
            && head_line < state.scroll + visible
            && head_visual >= left
            && head_visual < left + text_w
        {
            let x = inner.x as usize + gutter + (head_visual - left);
            let y = inner.y as usize + (head_line - state.scroll);
            if x < usize::from(inner.x + inner.width) && y < usize::from(inner.y + inner.height) {
                frame.set_cursor_position((x as u16, y as u16));
            }
        }
    }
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
    let line = scroll + (y - inner.y) as usize;
    if line >= state.buffer.line_count() {
        return state.buffer.len_chars();
    }
    let gutter = gutter_width(state.buffer.line_count());
    let column = usize::from(x - inner.x).saturating_sub(gutter);
    let target = state.left_col + column;
    state.buffer.char_at_visual_column(line, target)
}

/// Width in cells of the line-number gutter (at least three digits + space).
pub fn gutter_width(line_count: usize) -> usize {
    line_count.max(1).to_string().len().max(3) + 1
}

/// Render the editor search prompt (/ pattern).
pub fn render_search_prompt(frame: &mut Frame<'_>, area: Rect, pattern: &str, theme: &Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title("search")
        .border_style(Style::new().fg(theme.accent()))
        .style(Style::new().fg(theme.foreground()));
    let text = format!("/{pattern}");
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
