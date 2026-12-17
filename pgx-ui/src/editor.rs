use crate::theme::Theme;
use pgx_edit::{
    editor::EditorState,
    highlight::{TokenKind, lex},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};
use unicode_width::UnicodeWidthChar;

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
        .style(Style::new().fg(theme.foreground()));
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
    let text_w = (inner.width as usize).saturating_sub(4).max(1);
    let mut lines = Vec::with_capacity(visible);

    for line in state.scroll..(state.scroll + visible).min(state.buffer.line_count()) {
        let start = state.buffer.line_start(line);
        let end = state.buffer.line_end(line);
        let chars: Vec<char> = state.buffer.slice(start, end).chars().collect();
        let mut spans = vec![Span::styled(
            format!("{:>3} ", line + 1),
            Style::new().fg(theme.muted()),
        )];
        let mut visual = 0usize;

        for (column, ch) in chars.iter().enumerate() {
            let index = start + column;
            let width = ch.width().unwrap_or(0);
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
                style = style.bg(theme.accent()).fg(theme.background());
            }
            if error_pos == Some(index) {
                style = style.fg(theme.color("#D97062")).underlined();
            }
            if index == head {
                style = style.bg(theme.accent()).fg(theme.background());
            }
            spans.push(Span::styled(ch.to_string(), style));
        }

        if head == end && line == head_line && visual >= left && visual < left + text_w {
            spans.push(Span::styled(
                " ",
                Style::new().bg(theme.accent()).fg(theme.background()),
            ));
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn token_style(kind: TokenKind, theme: &Theme) -> Style {
    let color = match kind {
        TokenKind::Keyword => theme.color("#5B9BD5"),
        TokenKind::String => theme.color("#C7D9A8"),
        TokenKind::Number => theme.color("#E9B44C"),
        TokenKind::Comment => theme.color("#6C8792"),
        TokenKind::Function => theme.color("#9FC8D9"),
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
    let column = usize::from(x - inner.x).saturating_sub(4);
    let target = state.left_col + column;
    state.buffer.char_at_visual_column(line, target)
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
