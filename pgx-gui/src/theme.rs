//! Fieldnote visual system: light paper canvas, cool blue accent, mono data.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
    TextStyle,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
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
static BUNDLED_FONTS: AtomicBool = AtomicBool::new(false);

fn palette() -> Palette {
    if DARK_MODE.load(Ordering::Relaxed) {
        DARK
    } else {
        LIGHT
    }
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
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "dark" | "night" | "nightdock" | "midnight" | "black"
    )
}

pub fn using_bundled_fonts() -> bool {
    BUNDLED_FONTS.load(Ordering::Relaxed)
}

pub fn apply(ctx: &egui::Context, theme_name: &str) {
    let dark = is_dark_theme(theme_name);
    DARK_MODE.store(dark, Ordering::Relaxed);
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
