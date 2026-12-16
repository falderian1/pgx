use ratatui::style::Color;
use serde::Deserialize;

/// Helix-like theme, stored as hex strings so it can come from TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub background: String,
    pub foreground: String,
    pub muted: String,
    pub accent: String,
    pub border: String,
    /// VS Code-style blue status bar fill.
    pub status: String,
    /// Sidebar / tab-bar background.
    pub sidebar: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: "#0E1419".into(),
            foreground: "#DDE7EB".into(),
            muted: "#8AA0AB".into(),
            accent: "#E9B44C".into(),
            border: "#2B3E49".into(),
            status: "#007ACC".into(),
            sidebar: "#16212A".into(),
        }
    }
}

impl Theme {
    /// Built-in themes. Unknown names fall back to the default theme.
    pub fn builtin(name: &str) -> Self {
        match name {
            "petrol" => Self::petrol(),
            _ => Self::default(),
        }
    }

    fn petrol() -> Self {
        Self {
            background: "#101A20".into(),
            foreground: "#E2ECEF".into(),
            muted: "#7F9AA6".into(),
            accent: "#5B9BD5".into(),
            border: "#253742".into(),
            status: "#007ACC".into(),
            sidebar: "#1B2B35".into(),
        }
    }

    pub fn foreground(&self) -> Color {
        self.color(&self.foreground)
    }

    pub fn muted(&self) -> Color {
        self.color(&self.muted)
    }

    pub fn accent(&self) -> Color {
        self.color(&self.accent)
    }

    pub fn border(&self) -> Color {
        self.color(&self.border)
    }

    pub fn status(&self) -> Color {
        self.color(&self.status)
    }

    pub fn sidebar(&self) -> Color {
        self.color(&self.sidebar)
    }

    pub fn background(&self) -> Color {
        self.color(&self.background)
    }

    pub fn color(&self, hex: &str) -> Color {
        parse_hex(hex).unwrap_or(Color::Reset)
    }
}

fn parse_hex(value: &str) -> Option<Color> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    if digits.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&digits[0..2], 16).ok()?;
    let g = u8::from_str_radix(&digits[2..4], 16).ok()?;
    let b = u8::from_str_radix(&digits[4..6], 16).ok()?;
    Some(Color::Rgb(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::{Theme, parse_hex};
    use ratatui::style::Color;

    #[test]
    fn parses_six_digit_hex() {
        assert_eq!(parse_hex("#112233"), Some(Color::Rgb(0x11, 0x22, 0x33)));
        assert_eq!(parse_hex("112233"), Some(Color::Rgb(0x11, 0x22, 0x33)));
    }

    #[test]
    fn rejects_bad_hex() {
        assert_eq!(parse_hex("#abc"), None);
        assert_eq!(parse_hex("#GGHHII"), None);
    }

    #[test]
    fn unknown_theme_falls_back_to_default() {
        assert_eq!(Theme::builtin("missing").accent, Theme::default().accent);
        assert_eq!(Theme::builtin("petrol").accent, "#5B9BD5");
    }
}
