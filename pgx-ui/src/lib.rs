//! ratatui widgets for pgx.

/// Placeholder used by the scaffold's widget test.
pub fn empty_line() -> &'static str {
    ""
}

/// Built-in accent used until the theme struct lands in M1.
pub fn accent_color() -> ratatui::style::Color {
    ratatui::style::Color::Yellow
}

#[cfg(test)]
mod tests {
    use super::{accent_color, empty_line};

    #[test]
    fn workspace_is_testable() {
        assert_eq!(empty_line(), "");
        assert_eq!(accent_color(), ratatui::style::Color::Yellow);
    }
}
