use ratatui::style::Color;
use ratatui::widgets::BorderType;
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
    /// Frame chrome: `plain`, `rounded`, `double` or `thick`.
    pub chrome: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self::vscode()
    }
}

/// Built-in palette names in gallery / settings order.
pub const BUILTIN_THEMES: &[&str] = &[
    "vscode",
    "petrol",
    "terminal",
    "nord",
    "tokyo",
    "catppuccin",
    "beacon",
    "atrium",
    "velvet",
];

impl Theme {
    /// Built-in themes. Unknown names fall back to the default (`vscode`).
    pub fn builtin(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "petrol" => Self::petrol(),
            "terminal" | "auto" => Self::terminal(),
            "nord" => Self::nord(),
            "tokyo" | "tokyo-night" => Self::tokyo_night(),
            "catppuccin" | "catppuccin-mocha" => Self::catppuccin(),
            "beacon" => Self::beacon(),
            "atrium" => Self::atrium(),
            "velvet" => Self::velvet(),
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
            "chrome" => self.chrome.as_str(),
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
            "chrome" => &mut self.chrome,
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
            chrome: "plain".into(),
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
            chrome: "plain".into(),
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
            chrome: "plain".into(),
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
            chrome: "plain".into(),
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
            chrome: "plain".into(),
        }
    }

    fn beacon() -> Self {
        Self {
            background: "#0E1418".into(),
            foreground: "#E5EEF0".into(),
            muted: "#9BB0B6".into(),
            accent: "#F2B544".into(),
            border: "#2A3A42".into(),
            status: "#1F6B70".into(),
            sidebar: "#090F12".into(),
            keyword: "#72C7E8".into(),
            string: "#A9D18E".into(),
            number: "#F2B544".into(),
            comment: "#93A8AE".into(),
            function: "#E9DF9B".into(),
            null_value: "#D4A6E8".into(),
            highlight: "#F2B544".into(),
            error: "#F58A7A".into(),
            success: "#84D8A9".into(),
            chrome: "plain".into(),
        }
    }

    fn atrium() -> Self {
        Self {
            background: "#F2F5F1".into(),
            foreground: "#17211F".into(),
            muted: "#566762".into(),
            accent: "#2452C9".into(),
            border: "#B4C0B4".into(),
            status: "#1C4D49".into(),
            sidebar: "#E3EBE6".into(),
            keyword: "#1D4FBF".into(),
            string: "#236B45".into(),
            number: "#9A4A19".into(),
            comment: "#5A6B67".into(),
            function: "#673A9E".into(),
            null_value: "#983D6D".into(),
            highlight: "#8A5A00".into(),
            error: "#B1231C".into(),
            success: "#1B6B43".into(),
            chrome: "rounded".into(),
        }
    }

    fn velvet() -> Self {
        Self {
            background: "#171426".into(),
            foreground: "#ECE8F6".into(),
            muted: "#A7A2C4".into(),
            accent: "#FF8E68".into(),
            border: "#383253".into(),
            status: "#5B4AB0".into(),
            sidebar: "#0E0C1C".into(),
            keyword: "#BBAAFF".into(),
            string: "#8EDEB8".into(),
            number: "#FFB86B".into(),
            comment: "#9792B8".into(),
            function: "#FF9A78".into(),
            null_value: "#F29BD8".into(),
            highlight: "#F4D36A".into(),
            error: "#FF6B81".into(),
            success: "#82E0B7".into(),
            chrome: "double".into(),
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
            chrome: "plain".into(),
        }
    }

    pub fn foreground(&self) -> Color {
        self.color(&self.foreground)
    }

    /// Border glyph style for pane and overlay frames.
    pub fn border_type(&self) -> BorderType {
        match self.chrome.as_str() {
            "rounded" => BorderType::Rounded,
            "double" => BorderType::Double,
            "thick" => BorderType::Thick,
            _ => BorderType::Plain,
        }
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

    /// Text drawn on top of a `success`-filled badge.
    pub fn on_success(&self) -> Color {
        readable_on(&self.success, Color::White)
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

/// Parse a terminal color scheme into a `Theme`.
///
/// Supports Xresources (`*.color0: #112233`), kitty.conf (`color0 #112233`)
/// and Alacritty TOML (`[colors.primary]`, `[colors.normal]`,
/// `[colors.bright]`). Background and foreground are required; missing ANSI
/// slots keep the built-in defaults.
///
/// Mapping: color0 -> sidebar, color1 -> error, color2 -> success/string,
/// color3 -> number/highlight, color4 -> accent/keyword/status,
/// color5 -> null_value, color6 -> function, color8 -> comment/muted/border.
pub fn from_terminal_scheme(text: &str) -> Result<Theme, String> {
    if text.trim().is_empty() {
        return Err("empty terminal color scheme".into());
    }
    let scheme = if looks_like_alacritty(text) {
        parse_alacritty(text)?
    } else if looks_like_xresources(text) {
        parse_xresources(text)?
    } else {
        parse_kitty(text)?
    };
    build_theme(scheme)
}

#[derive(Default)]
struct SchemeColors {
    background: Option<String>,
    foreground: Option<String>,
    palette: [Option<String>; 16],
}

impl SchemeColors {
    fn is_empty(&self) -> bool {
        self.background.is_none()
            && self.foreground.is_none()
            && self.palette.iter().all(Option::is_none)
    }

    fn set(&mut self, key: &str, raw: &str) -> Result<(), String> {
        let color = parse_color_value(key, raw)?;
        match key {
            "background" => self.background = Some(color),
            "foreground" => self.foreground = Some(color),
            other => {
                let index =
                    ansi_index(other).ok_or_else(|| format!("unknown color key: {other}"))?;
                self.palette[index] = Some(color);
            }
        }
        Ok(())
    }

    fn set_palette(&mut self, label: &str, index: usize, raw: &str) -> Result<(), String> {
        self.palette[index] = Some(parse_color_value(label, raw)?);
        Ok(())
    }
}

fn parse_color_value(label: &str, raw: &str) -> Result<String, String> {
    normalize_color(raw).ok_or_else(|| format!("invalid color for {label}: {}", raw.trim()))
}

fn normalize_color(raw: &str) -> Option<String> {
    let value = raw.trim().trim_matches(|ch| ch == '"' || ch == '\'').trim();
    if let Some(rest) = value.strip_prefix("rgb:") {
        let mut parts = rest.split('/');
        let r = parse_rgb_component(parts.next()?)?;
        let g = parse_rgb_component(parts.next()?)?;
        let b = parse_rgb_component(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        return Some(format!("#{r:02x}{g:02x}{b:02x}"));
    }
    let digits = value.strip_prefix('#').unwrap_or(value);
    if !digits.is_ascii() || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => Some(format!("#{}", digits.to_ascii_lowercase())),
        3 => {
            let mut expanded = String::with_capacity(7);
            expanded.push('#');
            for ch in digits.chars() {
                expanded.push(ch.to_ascii_lowercase());
                expanded.push(ch.to_ascii_lowercase());
            }
            Some(expanded)
        }
        _ => None,
    }
}

fn parse_rgb_component(component: &str) -> Option<u8> {
    if component.is_empty()
        || component.len() > 4
        || !component.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let value = u32::from_str_radix(component, 16).ok()?;
    let max = (1u32 << (4 * component.len())) - 1;
    Some(((value * 255 + max / 2) / max) as u8)
}

fn ansi_index(key: &str) -> Option<usize> {
    let digits = key.strip_prefix("color")?;
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let index: usize = digits.parse().ok()?;
    (index < 16).then_some(index)
}

fn canonical_key(raw: &str) -> Option<String> {
    let key = raw.trim().to_ascii_lowercase();
    if matches!(key.as_str(), "background" | "foreground") || ansi_index(&key).is_some() {
        Some(key)
    } else {
        None
    }
}

fn looks_like_alacritty(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim().to_ascii_lowercase();
        line.starts_with('[') && line.ends_with(']') && line.contains("colors")
    })
}

fn looks_like_xresources(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('!') || line.starts_with('#') {
            return false;
        }
        let Some((key, _)) = line.split_once(':') else {
            return false;
        };
        let leaf = key.rsplit(['.', '*']).next().unwrap_or(key);
        canonical_key(leaf).is_some()
    })
}

fn parse_xresources(text: &str) -> Result<SchemeColors, String> {
    let mut scheme = SchemeColors::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('!') || line.starts_with('#') {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once(':') else {
            continue;
        };
        let leaf = raw_key.rsplit(['.', '*']).next().unwrap_or(raw_key);
        let Some(key) = canonical_key(leaf) else {
            continue;
        };
        scheme.set(&key, raw_value)?;
    }
    Ok(scheme)
}

fn parse_kitty(text: &str) -> Result<SchemeColors, String> {
    let mut scheme = SchemeColors::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (raw_key, raw_value) = if let Some((key, value)) = line.split_once('=') {
            (key, value)
        } else {
            let mut parts = line.splitn(2, char::is_whitespace);
            let Some(key) = parts.next() else {
                continue;
            };
            let Some(value) = parts.next() else {
                continue;
            };
            (key, value)
        };
        let Some(key) = canonical_key(raw_key) else {
            continue;
        };
        scheme.set(&key, raw_value)?;
    }
    Ok(scheme)
}

fn parse_alacritty(text: &str) -> Result<SchemeColors, String> {
    let mut scheme = SchemeColors::default();
    let mut section = String::new();
    for line in text.lines() {
        let line = strip_toml_comment(line);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let value = raw_value.trim();
        match section.as_str() {
            "colors.primary" if matches!(key.as_str(), "background" | "foreground") => {
                scheme.set(&key, value)?;
            }
            "colors.normal" => {
                if let Some(index) = ansi_name_index(&key) {
                    scheme.set_palette(&key, index, value)?;
                }
            }
            "colors.bright" => {
                if let Some(index) = ansi_name_index(&key) {
                    scheme.set_palette(&key, index + 8, value)?;
                }
            }
            _ => {}
        }
    }
    Ok(scheme)
}

fn ansi_name_index(name: &str) -> Option<usize> {
    Some(match name {
        "black" => 0,
        "red" => 1,
        "green" => 2,
        "yellow" => 3,
        "blue" => 4,
        "magenta" => 5,
        "cyan" => 6,
        "white" => 7,
        _ => return None,
    })
}

fn strip_toml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if let Some(active) = quote {
            if active == '"' && ch == '\\' && !escaped {
                escaped = true;
                continue;
            }
            if ch == active && !escaped {
                quote = None;
            }
            escaped = false;
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            escaped = false;
        } else if ch == '#' {
            return &line[..index];
        }
    }
    line
}

fn build_theme(scheme: SchemeColors) -> Result<Theme, String> {
    if scheme.is_empty() {
        return Err("unrecognized terminal color scheme".into());
    }
    let background = scheme
        .background
        .ok_or_else(|| "incomplete terminal color scheme: missing background".to_string())?;
    let foreground = scheme
        .foreground
        .ok_or_else(|| "incomplete terminal color scheme: missing foreground".to_string())?;
    let mut theme = Theme {
        background,
        foreground,
        ..Default::default()
    };
    let palette = &scheme.palette;
    if let Some(color) = &palette[0] {
        theme.sidebar.clone_from(color);
    }
    if let Some(color) = &palette[1] {
        theme.error.clone_from(color);
    }
    if let Some(color) = &palette[2] {
        theme.success.clone_from(color);
        theme.string.clone_from(color);
    }
    if let Some(color) = &palette[3] {
        theme.number.clone_from(color);
        theme.highlight.clone_from(color);
    }
    if let Some(color) = &palette[4] {
        theme.accent.clone_from(color);
        theme.keyword.clone_from(color);
        theme.status.clone_from(color);
    }
    if let Some(color) = &palette[5] {
        theme.null_value.clone_from(color);
    }
    if let Some(color) = &palette[6] {
        theme.function.clone_from(color);
    }
    if let Some(color) = palette[8].as_ref().or(palette[7].as_ref()) {
        theme.comment.clone_from(color);
        theme.muted.clone_from(color);
        theme.border.clone_from(color);
    }
    Ok(theme)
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
    use super::{Theme, from_terminal_scheme, parse_hex};
    use ratatui::style::Color;

    #[test]
    fn parses_six_digit_hex() {
        assert_eq!(parse_hex("#112233"), Some(Color::Rgb(0x11, 0x22, 0x33)));
        assert_eq!(parse_hex("112233"), Some(Color::Rgb(0x11, 0x22, 0x33)));
        for name in super::BUILTIN_THEMES
            .iter()
            .filter(|name| **name != "terminal")
        {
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
        for name in crate::theme::BUILTIN_THEMES
            .iter()
            .filter(|name| **name != "terminal")
        {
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
            assert!(
                color_contrast(theme.on_success(), theme.success()) >= 4.5,
                "{name}: success badge text contrast is {:.2}:1",
                color_contrast(theme.on_success(), theme.success())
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
    fn dark_success_uses_light_ink_and_light_success_uses_dark_ink() {
        assert_eq!(
            Theme::builtin("atrium").on_success(),
            Color::Rgb(255, 255, 255)
        );
        assert_eq!(Theme::builtin("beacon").on_success(), Color::Black);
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

    #[test]
    fn parses_xresources_scheme() {
        let text = "\
! comment
*.foreground: #D4D4D4
*.background: #1E1E1E
*color0: #000000
*.color1: #cc6666
*.color2: #b5bd68
*.color3: #f0c674
*.color4: #81a2be
*.color5: #aa5599
*.color6: #8abeb7
*.color8: #666666
*.font: monospace
";
        let theme = from_terminal_scheme(text).expect("xresources scheme");
        assert_eq!(theme.background(), Color::Rgb(0x1e, 0x1e, 0x1e));
        assert_eq!(theme.foreground(), Color::Rgb(0xd4, 0xd4, 0xd4));
        assert_eq!(theme.sidebar(), Color::Rgb(0x00, 0x00, 0x00));
        assert_eq!(theme.error(), Color::Rgb(0xcc, 0x66, 0x66));
        assert_eq!(theme.success(), Color::Rgb(0xb5, 0xbd, 0x68));
        assert_eq!(theme.string(), Color::Rgb(0xb5, 0xbd, 0x68));
        assert_eq!(theme.number(), Color::Rgb(0xf0, 0xc6, 0x74));
        assert_eq!(theme.highlight(), Color::Rgb(0xf0, 0xc6, 0x74));
        assert_eq!(theme.accent(), Color::Rgb(0x81, 0xa2, 0xbe));
        assert_eq!(theme.keyword(), Color::Rgb(0x81, 0xa2, 0xbe));
        assert_eq!(theme.status(), Color::Rgb(0x81, 0xa2, 0xbe));
        assert_eq!(theme.null_value(), Color::Rgb(0xaa, 0x55, 0x99));
        assert_eq!(theme.function(), Color::Rgb(0x8a, 0xbe, 0xb7));
        assert_eq!(theme.comment(), Color::Rgb(0x66, 0x66, 0x66));
        assert_eq!(theme.muted(), Color::Rgb(0x66, 0x66, 0x66));
        assert_eq!(theme.background, "#1e1e1e");
    }

    #[test]
    fn parses_kitty_scheme() {
        let text = "\
# kitty config
background #282828
foreground #ebdbb2
color0 #282828
color1 #cc241d
color2 #98971a
color4 #458588
color8 #928374
font_size 12
";
        let theme = from_terminal_scheme(text).expect("kitty scheme");
        assert_eq!(theme.background, "#282828");
        assert_eq!(theme.foreground, "#ebdbb2");
        assert_eq!(theme.background(), Color::Rgb(0x28, 0x28, 0x28));
        assert_eq!(theme.foreground(), Color::Rgb(0xeb, 0xdb, 0xb2));
        assert_eq!(theme.sidebar(), Color::Rgb(0x28, 0x28, 0x28));
        assert_eq!(theme.error(), Color::Rgb(0xcc, 0x24, 0x1d));
        assert_eq!(theme.success(), Color::Rgb(0x98, 0x97, 0x1a));
        assert_eq!(theme.accent(), Color::Rgb(0x45, 0x85, 0x88));
        assert_eq!(theme.comment(), Color::Rgb(0x92, 0x83, 0x74));
    }

    #[test]
    fn parses_alacritty_scheme() {
        let text = r##"
# alacritty theme
[colors.primary]
background = "#1d1f21" # inline comment
foreground = '#c5c8c6'

[colors.normal]
black = "#1d1f21"
red = "#cc6666"
green = "#b5bd68"
yellow = "#f0c674"
blue = "#81a2be"
magenta = "#aa5599"
cyan = "#8abeb7"
white = "#c5c8c6"

[colors.bright]
black = "#666666"
"##;
        let theme = from_terminal_scheme(text).expect("alacritty scheme");
        assert_eq!(theme.background(), Color::Rgb(0x1d, 0x1f, 0x21));
        assert_eq!(theme.foreground(), Color::Rgb(0xc5, 0xc8, 0xc6));
        assert_eq!(theme.error(), Color::Rgb(0xcc, 0x66, 0x66));
        assert_eq!(theme.success(), Color::Rgb(0xb5, 0xbd, 0x68));
        assert_eq!(theme.number(), Color::Rgb(0xf0, 0xc6, 0x74));
        assert_eq!(theme.accent(), Color::Rgb(0x81, 0xa2, 0xbe));
        assert_eq!(theme.null_value(), Color::Rgb(0xaa, 0x55, 0x99));
        assert_eq!(theme.function(), Color::Rgb(0x8a, 0xbe, 0xb7));
        // Bright black supplies comment/muted when color8 is absent.
        assert_eq!(theme.comment(), Color::Rgb(0x66, 0x66, 0x66));
    }

    #[test]
    fn rejects_invalid_schemes() {
        assert!(from_terminal_scheme("").unwrap_err().contains("empty"));
        assert!(
            from_terminal_scheme("   \n\t")
                .unwrap_err()
                .contains("empty")
        );
        assert!(
            from_terminal_scheme("hello world\nnot a scheme")
                .unwrap_err()
                .contains("unrecognized")
        );
        assert!(
            from_terminal_scheme("# only comments\nfont_size 14")
                .unwrap_err()
                .contains("unrecognized")
        );
        let missing_fg = "*.background: #101010\n*.color1: #ff0000\n";
        assert!(
            from_terminal_scheme(missing_fg)
                .unwrap_err()
                .contains("missing foreground")
        );
        let missing_bg = "foreground #ffffff\n";
        assert!(
            from_terminal_scheme(missing_bg)
                .unwrap_err()
                .contains("missing background")
        );
        let bad_color = "*.background: #101010\n*.foreground: nothex\n";
        assert!(
            from_terminal_scheme(bad_color)
                .unwrap_err()
                .contains("invalid color")
        );
    }

    #[test]
    fn chrome_component_round_trips_and_controls_border_type() {
        use ratatui::widgets::BorderType;
        let mut theme = Theme::default();
        assert_eq!(theme.component("chrome"), Some("plain"));
        assert_eq!(theme.border_type(), BorderType::Plain);
        assert!(theme.set_component("chrome", "rounded"));
        assert_eq!(theme.component("chrome"), Some("rounded"));
        assert_eq!(theme.border_type(), BorderType::Rounded);
        assert!(theme.set_component("chrome", "double"));
        assert_eq!(theme.border_type(), BorderType::Double);
        assert!(theme.set_component("chrome", "thick"));
        assert_eq!(theme.border_type(), BorderType::Thick);
        assert!(theme.set_component("chrome", "unexpected"));
        assert_eq!(theme.border_type(), BorderType::Plain);
        assert!(!theme.set_component("not_a_component", "x"));
    }
}
