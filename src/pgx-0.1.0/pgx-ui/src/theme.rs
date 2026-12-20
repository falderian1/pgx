use ratatui::style::Color;
use serde::Deserialize;

/// Theme stored as hex strings so it can come from TOML.
///
/// The default is the VS Code Dark+ palette: charcoal editor, darker sidebar,
/// blue focus/status accents, and the usual SQL token colors.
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
    pub keyword: String,
    pub string: String,
    pub number: String,
    pub comment: String,
    pub function: String,
    pub null_value: String,
    pub highlight: String,
    pub error: String,
    pub success: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self::vscode()
    }
}

impl Theme {
    /// Built-in themes. Unknown names fall back to the default (`vscode`).
    pub fn builtin(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "petrol" => Self::petrol(),
            "terminal" | "auto" => Self::terminal(),
            _ => Self::vscode(),
        }
    }

    fn vscode() -> Self {
        Self {
            background: "#1E1E1E".into(),
            foreground: "#D4D4D4".into(),
            muted: "#858585".into(),
            accent: "#007ACC".into(),
            border: "#3C3C3C".into(),
            status: "#007ACC".into(),
            sidebar: "#252526".into(),
            keyword: "#569CD6".into(),
            string: "#CE9178".into(),
            number: "#B5CEA8".into(),
            comment: "#6A9955".into(),
            function: "#DCDCAA".into(),
            null_value: "#C586C0".into(),
            highlight: "#E5C07B".into(),
            error: "#F48771".into(),
            success: "#89D185".into(),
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
            keyword: "#5B9BD5".into(),
            string: "#C7D9A8".into(),
            number: "#E9B44C".into(),
            comment: "#6C8792".into(),
            function: "#9FC8D9".into(),
            null_value: "#B08BD4".into(),
            highlight: "#E9B44C".into(),
            error: "#D97062".into(),
            success: "#73C991".into(),
        }
    }

    /// Third built-in theme: no fixed RGB colors, so the TUI inherits the
    /// terminal's own palette/background/foreground. Syntax uses ANSI slots
    /// ("blue", "green", ...) which terminals remap to their color scheme.
    fn terminal() -> Self {
        Self {
            background: "reset".into(),
            foreground: "reset".into(),
            muted: "darkgray".into(),
            accent: "cyan".into(),
            border: "darkgray".into(),
            status: "blue".into(),
            sidebar: "reset".into(),
            keyword: "blue".into(),
            string: "green".into(),
            number: "yellow".into(),
            comment: "darkgray".into(),
            function: "cyan".into(),
            null_value: "magenta".into(),
            highlight: "yellow".into(),
            error: "red".into(),
            success: "green".into(),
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

    /// Text drawn on top of an `accent`-filled selection/cursor/tab.
    pub fn on_accent(&self) -> Color {
        if parse_hex(&self.accent).is_some() {
            Color::Rgb(255, 255, 255)
        } else {
            Color::Black
        }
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

    pub fn keyword(&self) -> Color {
        self.color(&self.keyword)
    }

    pub fn string(&self) -> Color {
        self.color(&self.string)
    }

    pub fn number(&self) -> Color {
        self.color(&self.number)
    }

    pub fn comment(&self) -> Color {
        self.color(&self.comment)
    }

    pub fn function(&self) -> Color {
        self.color(&self.function)
    }

    pub fn null_value(&self) -> Color {
        self.color(&self.null_value)
    }

    pub fn highlight(&self) -> Color {
        self.color(&self.highlight)
    }

    pub fn error(&self) -> Color {
        self.color(&self.error)
    }

    pub fn success(&self) -> Color {
        self.color(&self.success)
    }

    pub fn color(&self, hex: &str) -> Color {
        parse_hex(hex)
            .or_else(|| parse_ansi(hex))
            .unwrap_or(Color::Reset)
    }
}

fn parse_ansi(name: &str) -> Option<Color> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "reset" | "default" | "terminal" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "gray" | "grey" => Color::Gray,
        "darkgray" | "darkgrey" => Color::DarkGray,
        "lightred" => Color::LightRed,
        "lightgreen" => Color::LightGreen,
        "lightyellow" => Color::LightYellow,
        "lightblue" => Color::LightBlue,
        "lightmagenta" => Color::LightMagenta,
        "lightcyan" => Color::LightCyan,
        "white" => Color::White,
        _ => return None,
    })
}

fn parse_hex(value: &str) -> Option<Color> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    if digits.len() != 6 || !digits.is_ascii() {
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
        assert_eq!(parse_hex("aéabc"), None);
        assert_eq!(parse_hex("#aéabc"), None);
        assert_eq!(parse_hex("日本語"), None);
    }

    #[test]
    fn unknown_theme_falls_back_to_default() {
        assert_eq!(Theme::builtin("missing").accent, Theme::default().accent);
        assert_eq!(Theme::builtin("petrol").accent, "#5B9BD5");
    }

    #[test]
    fn terminal_theme_follows_terminal_palette() {
        let theme = Theme::builtin("terminal");
        assert_eq!(theme.background(), Color::Reset);
        assert_eq!(theme.foreground(), Color::Reset);
        assert_eq!(theme.sidebar(), Color::Reset);
        assert_eq!(theme.accent(), Color::Cyan);
        assert_eq!(theme.keyword(), Color::Blue);
        assert_eq!(theme.string(), Color::Green);
        assert_eq!(theme.number(), Color::Yellow);
        assert_eq!(theme.error(), Color::Red);
        assert_eq!(theme.on_accent(), Color::Black);
        assert_eq!(Theme::builtin("auto").accent(), Color::Cyan);
        // Hex theme keeps white-on-accent.
        assert_eq!(Theme::default().on_accent(), Color::Rgb(255, 255, 255));
    }

    #[test]
    fn default_theme_is_vscode_dark() {
        let theme = Theme::default();
        assert_eq!(theme.background, "#1E1E1E");
        assert_eq!(theme.sidebar, "#252526");
        assert_eq!(theme.status, "#007ACC");
        assert_eq!(theme.keyword, "#569CD6");
        assert_eq!(theme.function, "#DCDCAA");
    }
}
