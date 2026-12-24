//! Toast notifications: transient one-line messages (LISTEN/NOTIFY, status).

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

/// A toast with its remaining lifetime in frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub frames_left: u16,
}

/// Toast bar state: at most one visible toast at a time, plus recent history.
#[derive(Debug, Clone, Default)]
pub struct ToastState {
    current: Option<Toast>,
    history: Vec<String>,
}

impl ToastState {
    /// Show a toast for `frames` frames (~60fps caller decides).
    pub fn show(&mut self, text: &str, frames: u16) {
        self.current = Some(Toast {
            text: text.to_owned(),
            frames_left: frames,
        });
        self.history.retain(|entry| entry != text);
        self.history.insert(0, text.to_owned());
        self.history.truncate(20);
    }

    /// Recent toast texts, newest first.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Tick once per frame; returns true while a toast is visible.
    pub fn tick(&mut self) -> bool {
        match &mut self.current {
            Some(toast) if toast.frames_left > 0 => {
                toast.frames_left -= 1;
                true
            }
            Some(_) => {
                self.current = None;
                true
            }
            None => false,
        }
    }

    pub fn text(&self) -> Option<&str> {
        self.current.as_ref().map(|toast| toast.text.as_str())
    }
}

/// Render the toast in the top-right corner of `area`.
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &ToastState, theme: &Theme) {
    let Some(text) = state.text() else { return };
    let max_text = area.width.saturating_sub(2) as usize;
    let mut fitted = text.to_owned();
    if UnicodeWidthStr::width(fitted.as_str()) > max_text {
        let mut out = String::new();
        let mut used = 0usize;
        let budget = max_text.saturating_sub(1);
        for ch in text.chars() {
            let width = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if used + width > budget {
                break;
            }
            out.push(ch);
            used += width;
        }
        out.push('…');
        fitted = out;
    }
    let width = (UnicodeWidthStr::width(fitted.as_str()) as u16 + 2).min(area.width);
    let popup = Rect {
        x: area.x + area.width.saturating_sub(width),
        y: area.y,
        width,
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {fitted} "),
            Style::new().bg(theme.accent()).fg(theme.on_accent()),
        ))),
        popup,
    );
}

#[cfg(test)]
mod tests {
    use super::ToastState;

    #[test]
    fn show_and_expire() {
        let mut state = ToastState::default();
        assert!(state.text().is_none());
        state.show("notify: job_done", 3);
        assert_eq!(state.text(), Some("notify: job_done"));
        assert!(state.tick());
        assert!(state.tick());
        assert!(state.tick());
        assert!(state.tick());
        assert!(state.text().is_none());
        assert!(!state.tick());
    }

    #[test]
    fn show_replaces() {
        let mut state = ToastState::default();
        state.show("first", 5);
        state.show("second", 2);
        assert_eq!(state.text(), Some("second"));
        assert_eq!(state.history(), ["second", "first"]);
    }
}
