use ratatui::style::Color;
use serde::{Deserialize, Serialize};

/// Theme stored as hex strings so it can come from TOML.
///
/// The default is the VS Code Dark+ palette: charcoal editor, darker sidebar,
/// blue focus/status accents, and the usual SQL token colors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
            "nord" => Self::nord(),
            "tokyo" | "tokyo-night" => Self::tokyo_night(),
            "catppuccin" | "catppuccin-mocha" => Self::catppuccin(),
            _ => Self::vscode(),
        }
    }

    /// Read a palette component by name (palette editor support).
    pub fn component(&self, key: &str) -> Option<&str> {
        Some(match key {
            "background" => self.background.as_str(),
            "foreground" => self.foreground.as_str(),
            "muted" => self.muted.as_str(),
            "accent" => self.accent.as_str(),
            "border" => self.border.as_str(),
            "status" => self.status.as_str(),
            "sidebar" => self.sidebar.as_str(),
            "keyword" => self.keyword.as_str(),
            "string" => self.string.as_str(),
            "number" => self.number.as_str(),
            "comment" => self.comment.as_str(),
            "function" => self.function.as_str(),
            "null_value" => self.null_value.as_str(),
            "highlight" => self.highlight.as_str(),
            "error" => self.error.as_str(),
            "success" => self.success.as_str(),
            _ => return None,
        })
    }

    /// Update one palette component; returns false for an unknown key.
    pub fn set_component(&mut self, key: &str, value: &str) -> bool {
        let slot = match key {
            "background" => &mut self.background,
            "foreground" => &mut self.foreground,
            "muted" => &mut self.muted,
            "accent" => &mut self.accent,
            "border" => &mut self.border,
            "status" => &mut self.status,
            "sidebar" => &mut self.sidebar,
            "keyword" => &mut self.keyword,
            "string" => &mut self.string,
            "number" => &mut self.number,
            "comment" => &mut self.comment,
            "function" => &mut self.function,
            "null_value" => &mut self.null_value,
            "highlight" => &mut self.highlight,
            "error" => &mut self.error,
            "success" => &mut self.success,
            _ => return false,
        };
        *slot = value.to_owned();
        true
    }

    fn vscode() -> Self {
        Self {
            background: "#1E1E1E".into(),
            foreground: "#D4D4D4".into(),
            muted: "#9D9D9D".into(),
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

    fn nord() -> Self {
        Self {
            background: "#2E3440".into(),
            foreground: "#D8DEE9".into(),
            muted: "#93A1BC".into(),
            accent: "#88C0D0".into(),
            border: "#3B4252".into(),
            status: "#5E81AC".into(),
            sidebar: "#272C36".into(),
            keyword: "#81A1C1".into(),
            string: "#A3BE8C".into(),
            number: "#C0A0C7".into(),
            comment: "#93A1BC".into(),
            function: "#88C0D0".into(),
            null_value: "#C0A0C7".into(),
            highlight: "#EBCB8B".into(),
            error: "#D98E96".into(),
            success: "#A3BE8C".into(),
        }
    }

    fn tokyo_night() -> Self {
        Self {
            background: "#1A1B26".into(),
            foreground: "#C0CAF5".into(),
            muted: "#8A93BD".into(),
            accent: "#7AA2F7".into(),
            border: "#3B4261".into(),
            status: "#7AA2F7".into(),
            sidebar: "#16161E".into(),
            keyword: "#BB9AF7".into(),
            string: "#9ECE6A".into(),
            number: "#FF9E64".into(),
            comment: "#8A93BD".into(),
            function: "#7AA2F7".into(),
            null_value: "#FF9E64".into(),
            highlight: "#E0AF68".into(),
            error: "#F7768E".into(),
            success: "#9ECE6A".into(),
        }
    }

    fn catppuccin() -> Self {
        Self {
            background: "#1E1E2E".into(),
            foreground: "#CDD6F4".into(),
            muted: "#9399B2".into(),
            accent: "#89B4FA".into(),
            border: "#313244".into(),
            status: "#89B4FA".into(),
            sidebar: "#181825".into(),
            keyword: "#CBA6F7".into(),
            string: "#A6E3A1".into(),
            number: "#FAB387".into(),
            comment: "#9399B2".into(),
            function: "#89B4FA".into(),
            null_value: "#F5C2E7".into(),
            highlight: "#F9E2AF".into(),
            error: "#F38BA8".into(),
            success: "#A6E3A1".into(),
        }
    }

    /// Terminal-palette theme: no fixed RGB colors, so the TUI inherits the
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
        readable_on(&self.accent, Color::Black)
    }

    /// Text drawn on top of the status bar fill.
    pub fn on_status(&self) -> Color {
        readable_on(&self.status, Color::White)
    }

    /// Accent color safe for foreground text on both background and sidebar.
    /// Light custom accents are brightened toward white when contrast is low.
    pub fn accent_text(&self) -> Color {
        let Some(Color::Rgb(ar, ag, ab)) = parse_hex(&self.accent) else {
            return self.accent();
        };
        let surfaces: Vec<f64> = [&self.background, &self.sidebar]
            .into_iter()
            .filter_map(|spec| match parse_hex(spec) {
                Some(Color::Rgb(r, g, b)) => Some(luminance(r, g, b)),
                _ => None,
            })
            .collect();
        let surfaces = if surfaces.is_empty() {
            vec![0.0]
        } else {
            surfaces
        };
        let contrast = |r: u8, g: u8, b: u8| {
            let l = luminance(r, g, b);
            surfaces
                .iter()
                .map(|&surface| {
                    let (hi, lo) = if l > surface {
                        (l, surface)
                    } else {
                        (surface, l)
                    };
                    (hi + 0.05) / (lo + 0.05)
                })
                .fold(f64::INFINITY, f64::min)
        };
        if contrast(ar, ag, ab) >= 4.5 {
            return self.accent();
        }
        for step in 1..=64 {
            let t = f64::from(step) / 64.0;
            let r = (f64::from(ar) + (255.0 - f64::from(ar)) * t).round() as u8;
            let g = (f64::from(ag) + (255.0 - f64::from(ag)) * t).round() as u8;
            let b = (f64::from(ab) + (255.0 - f64::from(ab)) * t).round() as u8;
            if contrast(r, g, b) >= 4.5 {
                return Color::Rgb(r, g, b);
            }
        }
        Color::Rgb(255, 255, 255)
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

/// WCAG relative luminance for an sRGB triple.
fn luminance(r: u8, g: u8, b: u8) -> f64 {
    let channel = |value: u8| {
        let c = f64::from(value) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// Pick white or near-black text for `spec`, keeping AA contrast (4.5:1)
/// when the value is a fixed hex color.
fn readable_on(spec: &str, fallback: Color) -> Color {
    if let Some(Color::Rgb(r, g, b)) = parse_hex(spec) {
        let bg = luminance(r, g, b);
        let white_ratio = 1.05 / (bg + 0.05);
        if white_ratio >= 4.5 {
            Color::Rgb(255, 255, 255)
        } else {
            Color::Black
        }
    } else {
        match parse_ansi(spec) {
            Some(
                Color::Cyan
                | Color::Yellow
                | Color::Gray
                | Color::White
                | Color::LightRed
                | Color::LightGreen
                | Color::LightYellow
                | Color::LightBlue
                | Color::LightMagenta
                | Color::LightCyan,
            ) => Color::Black,
            Some(Color::Reset) | None => fallback,
            Some(_) => Color::White,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Theme, parse_hex};
    use ratatui::style::Color;

    #[test]
    fn parses_six_digit_hex() {
        assert_eq!(parse_hex("#112233"), Some(Color::Rgb(0x11, 0x22, 0x33)));
        assert_eq!(parse_hex("112233"), Some(Color::Rgb(0x11, 0x22, 0x33)));
        for name in ["nord", "tokyo", "catppuccin", "petrol", "vscode"] {
            let theme = Theme::builtin(name);
            assert_ne!(theme.background(), Color::Reset, "{name}");
        }
        assert_eq!(Theme::builtin("terminal").background(), Color::Reset);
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

    fn color_luminance(color: Color) -> f64 {
        match color {
            Color::Rgb(r, g, b) => super::luminance(r, g, b),
            Color::Black => 0.0,
            Color::White => 1.0,
            other => panic!("unexpected color {other:?}"),
        }
    }

    fn color_contrast(a: Color, b: Color) -> f64 {
        let (la, lb) = (color_luminance(a), color_luminance(b));
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn builtin_hex_themes_meet_text_contrast() {
        for name in ["vscode", "petrol", "nord", "tokyo", "catppuccin"] {
            let theme = Theme::builtin(name);
            let bg = theme.background();
            let sidebar = theme.sidebar();
            for (label, color) in [
                ("foreground", theme.foreground()),
                ("muted", theme.muted()),
                ("keyword", theme.keyword()),
                ("string", theme.string()),
                ("number", theme.number()),
                ("comment", theme.comment()),
                ("function", theme.function()),
                ("null", theme.null_value()),
                ("highlight", theme.highlight()),
                ("error", theme.error()),
                ("success", theme.success()),
                ("accent_text", theme.accent_text()),
            ] {
                assert!(
                    color_contrast(color, bg) >= 4.5,
                    "{name}: {label} on background is {:.2}:1",
                    color_contrast(color, bg)
                );
            }
            for (label, color) in [
                ("foreground", theme.foreground()),
                ("muted", theme.muted()),
                ("accent_text", theme.accent_text()),
            ] {
                assert!(
                    color_contrast(color, sidebar) >= 4.5,
                    "{name}: {label} on sidebar is {:.2}:1",
                    color_contrast(color, sidebar)
                );
            }
            assert!(
                color_contrast(theme.on_accent(), theme.accent()) >= 4.5,
                "{name}: selection text contrast is {:.2}:1",
                color_contrast(theme.on_accent(), theme.accent())
            );
            assert!(
                color_contrast(theme.on_status(), theme.status()) >= 4.5,
                "{name}: status text contrast is {:.2}:1",
                color_contrast(theme.on_status(), theme.status())
            );
        }
    }

    #[test]
    fn light_accents_use_dark_ink() {
        for name in ["nord", "tokyo", "catppuccin"] {
            let theme = Theme::builtin(name);
            assert_eq!(theme.on_accent(), Color::Black, "{name}");
            assert_eq!(theme.on_status(), Color::Black, "{name}");
        }
    }

    #[test]
    fn accent_text_brightens_low_contrast_accent() {
        let theme = Theme::default();
        assert_ne!(theme.accent_text(), theme.accent());
        assert!(color_contrast(theme.accent_text(), theme.background()) >= 4.5);
        assert_eq!(
            Theme::builtin("nord").accent_text(),
            Theme::builtin("nord").accent()
        );
    }
}
