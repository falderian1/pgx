//! Fieldnote visual system: light paper canvas, cool blue accent, mono data.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
    TextStyle,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Clone, Copy)]
struct Palette {
    canvas: Color32,
    surface: Color32,
    panel: Color32,
    panel_hi: Color32,
    ink: Color32,
    muted: Color32,
    faint: Color32,
    line: Color32,
    line_strong: Color32,
    line_soft: Color32,
    blue: Color32,
    blue_soft: Color32,
    blue_cell: Color32,
    teal: Color32,
    teal_soft: Color32,
    amber: Color32,
    red: Color32,
    string: Color32,
    purple: Color32,
    comment: Color32,
    white: Color32,
    on_accent: Color32,
    row_alt: Color32,
    error_bg: Color32,
    error_line: Color32,
    danger_bg: Color32,
    danger_line: Color32,
}

const LIGHT: Palette = Palette {
    canvas: Color32::from_rgb(232, 237, 242),
    surface: Color32::from_rgb(249, 251, 253),
    panel: Color32::from_rgb(241, 245, 249),
    panel_hi: Color32::from_rgb(247, 249, 252),
    ink: Color32::from_rgb(23, 33, 43),
    muted: Color32::from_rgb(100, 116, 135),
    faint: Color32::from_rgb(147, 161, 177),
    line: Color32::from_rgb(213, 222, 232),
    line_strong: Color32::from_rgb(189, 202, 216),
    line_soft: Color32::from_rgb(237, 241, 246),
    blue: Color32::from_rgb(36, 87, 214),
    blue_soft: Color32::from_rgb(227, 236, 255),
    blue_cell: Color32::from_rgb(238, 244, 255),
    teal: Color32::from_rgb(20, 125, 111),
    teal_soft: Color32::from_rgb(233, 245, 242),
    amber: Color32::from_rgb(179, 107, 0),
    red: Color32::from_rgb(195, 67, 67),
    string: Color32::from_rgb(166, 80, 43),
    purple: Color32::from_rgb(138, 75, 156),
    comment: Color32::from_rgb(130, 145, 160),
    white: Color32::from_rgb(255, 255, 255),
    on_accent: Color32::from_rgb(255, 255, 255),
    row_alt: Color32::from_rgb(250, 252, 255),
    error_bg: Color32::from_rgb(253, 240, 239),
    error_line: Color32::from_rgb(240, 205, 202),
    danger_bg: Color32::from_rgb(253, 242, 242),
    danger_line: Color32::from_rgb(238, 203, 203),
};

const DARK: Palette = Palette {
    canvas: Color32::from_rgb(8, 19, 27),
    surface: Color32::from_rgb(12, 28, 37),
    panel: Color32::from_rgb(10, 24, 32),
    panel_hi: Color32::from_rgb(16, 37, 48),
    ink: Color32::from_rgb(219, 232, 238),
    muted: Color32::from_rgb(131, 160, 173),
    faint: Color32::from_rgb(88, 115, 128),
    line: Color32::from_rgb(29, 57, 71),
    line_strong: Color32::from_rgb(44, 82, 99),
    line_soft: Color32::from_rgb(22, 46, 58),
    blue: Color32::from_rgb(85, 214, 207),
    blue_soft: Color32::from_rgb(19, 43, 56),
    blue_cell: Color32::from_rgb(13, 47, 50),
    teal: Color32::from_rgb(116, 217, 159),
    teal_soft: Color32::from_rgb(22, 50, 42),
    amber: Color32::from_rgb(240, 180, 94),
    red: Color32::from_rgb(255, 122, 133),
    string: Color32::from_rgb(232, 178, 119),
    purple: Color32::from_rgb(195, 155, 240),
    comment: Color32::from_rgb(78, 108, 122),
    white: Color32::from_rgb(247, 252, 253),
    on_accent: Color32::from_rgb(4, 33, 38),
    row_alt: Color32::from_rgb(11, 23, 32),
    error_bg: Color32::from_rgb(48, 23, 28),
    error_line: Color32::from_rgb(108, 48, 58),
    danger_bg: Color32::from_rgb(48, 23, 28),
    danger_line: Color32::from_rgb(108, 48, 58),
};

static DARK_MODE: AtomicBool = AtomicBool::new(false);
static THEME_INDEX: AtomicUsize = AtomicUsize::new(0);
static BUNDLED_FONTS: AtomicBool = AtomicBool::new(false);
static CUSTOM_PALETTE: std::sync::Mutex<Option<Palette>> = std::sync::Mutex::new(None);

/// Built-in GUI theme presets, aligned with the TUI theme/design directions.
pub const THEME_PRESETS: &[(&str, &str, bool)] = &[
    ("fieldnote", "Fieldnote", false),
    ("nightdock", "Night Dock", true),
    ("beacon", "Beacon", true),
    ("atrium", "Atrium", false),
    ("velvet", "Velvet", true),
    ("nord", "Nord", true),
    ("tokyo", "Tokyo Night", true),
    ("catppuccin", "Catppuccin", true),
    ("petrol", "Petrol", true),
    ("terminal", "Terminal", true),
];

pub fn theme_presets() -> &'static [(&'static str, &'static str, bool)] {
    THEME_PRESETS
}

fn palette() -> Palette {
    if let Ok(custom) = CUSTOM_PALETTE.lock()
        && let Some(palette) = *custom
    {
        return palette;
    }
    let mut p = if DARK_MODE.load(Ordering::Relaxed) {
        DARK
    } else {
        LIGHT
    };
    match THEME_INDEX.load(Ordering::Relaxed) {
        2 => {
            // Beacon: amber signal + teal machine state.
            p.blue = Color32::from_rgb(242, 181, 68);
            p.blue_soft = Color32::from_rgb(48, 38, 22);
            p.blue_cell = Color32::from_rgb(43, 42, 30);
            p.teal = Color32::from_rgb(95, 190, 185);
            p.on_accent = Color32::from_rgb(14, 20, 24);
        }
        3 => {
            // Atrium daylight: cobalt navigation + deep green state.
            p.blue = Color32::from_rgb(36, 82, 201);
            p.blue_soft = Color32::from_rgb(224, 232, 250);
            p.blue_cell = Color32::from_rgb(234, 241, 255);
            p.teal = Color32::from_rgb(28, 77, 73);
        }
        4 => {
            // Velvet night studio: coral focus + lilac keywords.
            p.blue = Color32::from_rgb(255, 142, 104);
            p.blue_soft = Color32::from_rgb(52, 35, 47);
            p.blue_cell = Color32::from_rgb(50, 38, 56);
            p.purple = Color32::from_rgb(199, 184, 255);
            p.teal = Color32::from_rgb(142, 222, 184);
            p.on_accent = Color32::from_rgb(23, 20, 38);
        }
        5 => {
            // Nord: frost blue.
            p.blue = Color32::from_rgb(136, 192, 208);
            p.blue_soft = Color32::from_rgb(37, 51, 64);
            p.blue_cell = Color32::from_rgb(32, 48, 61);
            p.teal = Color32::from_rgb(163, 190, 140);
            p.on_accent = Color32::from_rgb(24, 33, 43);
        }
        6 => {
            // Tokyo Night: violet/blue night glow.
            p.blue = Color32::from_rgb(122, 162, 247);
            p.blue_soft = Color32::from_rgb(36, 40, 59);
            p.blue_cell = Color32::from_rgb(41, 46, 66);
            p.teal = Color32::from_rgb(125, 207, 255);
            p.purple = Color32::from_rgb(187, 154, 247);
        }
        7 => {
            // Catppuccin Mocha: pink/blue pastel accents.
            p.blue = Color32::from_rgb(137, 180, 250);
            p.blue_soft = Color32::from_rgb(49, 50, 68);
            p.blue_cell = Color32::from_rgb(49, 52, 76);
            p.teal = Color32::from_rgb(148, 226, 213);
            p.purple = Color32::from_rgb(203, 166, 247);
            p.amber = Color32::from_rgb(249, 226, 175);
        }
        8 => {
            // Petrol: blue steel with warm amber.
            p.blue = Color32::from_rgb(91, 155, 213);
            p.blue_soft = Color32::from_rgb(28, 50, 67);
            p.blue_cell = Color32::from_rgb(28, 57, 74);
            p.teal = Color32::from_rgb(86, 196, 182);
            p.on_accent = Color32::from_rgb(10, 29, 40);
        }
        9 => {
            // Terminal palette: neutral accent, ANSI-like accent text.
            p.blue = Color32::from_rgb(180, 190, 200);
            p.blue_soft = Color32::from_rgb(40, 46, 52);
            p.blue_cell = Color32::from_rgb(38, 45, 52);
            p.teal = Color32::from_rgb(130, 210, 160);
            p.on_accent = Color32::from_rgb(12, 16, 20);
        }
        _ => {}
    }
    p
}

fn preset_index(name: &str) -> usize {
    let lower = name.trim().to_ascii_lowercase();
    THEME_PRESETS
        .iter()
        .position(|(id, _, _)| *id == lower)
        .unwrap_or(1)
}

/// Parse terminal scheme text (Xresources/kitty/alacritty) and install a
/// custom palette. Returns the parsed theme label.
pub fn import_scheme(ctx: &egui::Context, text: &str) -> Result<String, String> {
    let mut fg = None;
    let mut bg = None;
    let mut accent = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('!') || line.starts_with('#') {
            continue;
        }
        let (key, value) = if let Some(rest) = line.strip_prefix(".URxvt.") {
            rest.split_once(':')
        } else if let Some(rest) = line.strip_prefix("URxvt.") {
            rest.split_once(':')
        } else if let Some(rest) = line.strip_prefix('*') {
            rest.split_once(':')
        } else {
            line.split_once([' ', '=', ':'])
        }
        .ok_or_else(|| format!("unrecognized theme line: {line}"))?;
        let key = key.trim().trim_start_matches('.').to_ascii_lowercase();
        let value = value.trim().trim_matches('"').trim_matches('\'');
        let color = parse_color(value);
        match key.as_str() {
            "foreground" | "fg" => fg = color,
            "background" | "bg" => bg = color,
            "color4" | "blue" | "accent" | "cursor" => accent = color,
            _ => {}
        }
    }
    let fg = fg.ok_or_else(|| "missing foreground color".to_owned())?;
    let bg = bg.ok_or_else(|| "missing background color".to_owned())?;
    let dark = luminance(bg) < luminance(fg);
    let mut p = if dark { DARK } else { LIGHT };
    p.ink = fg;
    p.surface = bg;
    p.canvas = mix(bg, fg, 0.05);
    p.panel = mix(bg, fg, 0.03);
    p.panel_hi = mix(bg, fg, 0.08);
    p.line = mix(bg, fg, 0.20);
    p.line_strong = mix(bg, fg, 0.30);
    p.line_soft = mix(bg, fg, 0.10);
    p.row_alt = mix(bg, fg, 0.025);
    if let Some(accent) = accent.or_else(|| parse_color("#3b82f6")) {
        p.blue = accent;
        p.blue_soft = mix(bg, accent, if dark { 0.25 } else { 0.15 });
        p.blue_cell = mix(bg, accent, if dark { 0.22 } else { 0.12 });
        p.on_accent = if luminance(accent) > 0.55 {
            Color32::from_rgb(12, 18, 22)
        } else {
            Color32::WHITE
        };
    }
    p.teal = mix(
        accent.unwrap_or(p.blue),
        Color32::from_rgb(60, 190, 150),
        0.5,
    );
    p.muted = mix(fg, bg, 0.35);
    p.faint = mix(fg, bg, 0.55);
    if let Ok(mut custom) = CUSTOM_PALETTE.lock() {
        *custom = Some(p);
    }
    DARK_MODE.store(dark, Ordering::Relaxed);
    apply_visuals(ctx, dark);
    Ok(if dark {
        "imported (dark)"
    } else {
        "imported (light)"
    }
    .into())
}

pub fn clear_custom_palette() {
    if let Ok(mut custom) = CUSTOM_PALETTE.lock() {
        *custom = None;
    }
}

fn parse_color(value: &str) -> Option<Color32> {
    let value = value
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches('#');
    if value.len() == 6
        && let Ok(hex) = u32::from_str_radix(value, 16)
    {
        return Some(Color32::from_rgb(
            ((hex >> 16) & 0xff) as u8,
            ((hex >> 8) & 0xff) as u8,
            (hex & 0xff) as u8,
        ));
    }
    if value.len() == 3 {
        let bytes: Vec<u8> = value
            .chars()
            .filter_map(|ch| ch.to_digit(16).map(|digit| (digit * 17) as u8))
            .collect();
        if bytes.len() == 3 {
            return Some(Color32::from_rgb(bytes[0], bytes[1], bytes[2]));
        }
    }
    None
}

fn luminance(color: Color32) -> f32 {
    (0.2126 * f32::from(color.r()) + 0.7152 * f32::from(color.g()) + 0.0722 * f32::from(color.b()))
        / 255.0
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix_ch = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    Color32::from_rgb(
        mix_ch(a.r(), b.r()),
        mix_ch(a.g(), b.g()),
        mix_ch(a.b(), b.b()),
    )
}

macro_rules! token {
    ($($name:ident),* $(,)?) => {
        $(
            pub fn $name() -> Color32 {
                palette().$name
            }
        )*
    };
}

token!(
    canvas,
    surface,
    panel,
    panel_hi,
    ink,
    muted,
    faint,
    line,
    line_strong,
    line_soft,
    blue,
    blue_soft,
    blue_cell,
    teal,
    teal_soft,
    amber,
    red,
    string,
    purple,
    comment,
    white,
    on_accent,
    row_alt,
    error_bg,
    error_line,
    danger_bg,
    danger_line,
);

pub fn is_dark_theme(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "imported" {
        return DARK_MODE.load(Ordering::Relaxed);
    }
    if let Some((_, _, dark)) = THEME_PRESETS.iter().find(|(id, _, _)| *id == lower) {
        return *dark;
    }
    matches!(
        lower.as_str(),
        "dark" | "night" | "nightdock" | "midnight" | "black"
    )
}

pub fn using_bundled_fonts() -> bool {
    BUNDLED_FONTS.load(Ordering::Relaxed)
}

pub fn apply(ctx: &egui::Context, theme_name: &str) {
    let dark = is_dark_theme(theme_name);
    DARK_MODE.store(dark, Ordering::Relaxed);
    let lower = theme_name.trim().to_ascii_lowercase();
    if lower != "imported" {
        if let Ok(mut custom) = CUSTOM_PALETTE.lock() {
            *custom = None;
        }
        THEME_INDEX.store(preset_index(theme_name), Ordering::Relaxed);
    }
    apply_visuals(ctx, dark);
}

fn apply_visuals(ctx: &egui::Context, dark: bool) {
    install_fonts(ctx);
    let p = palette();
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.override_text_color = Some(p.ink);
    visuals.panel_fill = p.surface;
    visuals.window_fill = p.surface;
    visuals.window_stroke = Stroke::new(1.0, p.line_strong);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = p.surface;
    visuals.text_edit_bg_color = Some(p.surface);
    visuals.faint_bg_color = p.panel;
    visuals.code_bg_color = p.surface;
    visuals.selection.bg_fill = p.blue_soft;
    visuals.selection.stroke = Stroke::new(1.0, p.blue);
    visuals.hyperlink_color = p.blue;
    visuals.warn_fg_color = p.amber;
    visuals.error_fg_color = p.red;
    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.inactive.bg_fill = p.surface;
    visuals.widgets.inactive.weak_bg_fill = p.surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.line);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.hovered.bg_fill = p.panel_hi;
    visuals.widgets.hovered.weak_bg_fill = p.panel_hi;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.line_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.active.bg_fill = p.blue_soft;
    visuals.widgets.active.weak_bg_fill = p.blue_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.blue);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.widgets.open.bg_fill = p.surface;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.line_strong);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.ink);
    visuals.button_frame = true;
    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.scroll.bar_width = 8.0;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(18.0, FontFamily::Proportional),
    );
    ctx.set_global_style(style);
}

/// Load system fonts when present, otherwise keep egui's bundled defaults.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut changed = false;
    let ui_paths = [
        "/usr/share/fonts/TTF/Roboto-Regular.ttf",
        "/usr/share/fonts/truetype/roboto/unhinted/RobotoTTF/Roboto-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    ];
    for path in ui_paths {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "fieldnote-ui".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "fieldnote-ui".to_owned());
            changed = true;
            break;
        }
    }
    let mono_paths = [
        "/usr/share/fonts/TTF/CaskaydiaCoveNerdFontMono-Regular.ttf",
        "/usr/share/fonts/TTF/Hack-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf",
    ];
    for path in mono_paths {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "fieldnote-mono".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "fieldnote-mono".to_owned());
            changed = true;
            break;
        }
    }
    for (name, path) in [
        (
            "fieldnote-symbols",
            "/usr/share/fonts/noto/NotoSansSymbols-Regular.ttf",
        ),
        (
            "fieldnote-symbols2",
            "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
        ),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push(name.to_owned());
            }
            changed = true;
        }
    }
    if !changed {
        eprintln!(
            "pgx-gui: no system UI/mono fonts found in common paths; using bundled egui fonts"
        );
    }
    if changed {
        ctx.set_fonts(fonts);
    }
}

pub fn primary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let (fg, fill, stroke) = if enabled {
        (on_accent(), blue(), blue())
    } else {
        (muted(), panel_hi(), line())
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(fg).strong())
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn secondary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text).color(muted()))
            .fill(surface())
            .stroke(Stroke::new(1.0, line()))
            .corner_radius(CornerRadius::same(6)),
    )
}

#[cfg(test)]
mod extra_tests {
    use super::*;

    #[test]
    fn imports_terminal_scheme_and_lists_presets() {
        assert!(theme_presets().len() >= 5);
        let ctx = egui::Context::default();
        let label = import_scheme(
            &ctx,
            "*.background: #101010\n*.foreground: #f0f0f0\n*.color4: #4488ff\n",
        )
        .expect("scheme");
        assert!(label.contains("dark"), "{label}");
        clear_custom_palette();
    }
}
