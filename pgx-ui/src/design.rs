//! Complete built-in TUI design directions.
//!
//! A design is a starting preset over the existing persisted settings: palette,
//! panel proportions, grid density and editing mode. Individual settings stay
//! editable after applying one.

use crate::layout::{LayoutState, Pane};
use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Design {
    pub name: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
    pub tree_width: f32,
    pub editor_height: f32,
    pub zebra: bool,
    pub row_numbers: bool,
    pub casual: bool,
    pub compact: bool,
    pub chrome: &'static str,
}

/// Recommended directions, in gallery order. Names are also theme names.
pub const DESIGNS: &[Design] = &[
    Design {
        name: "beacon",
        label: "Beacon",
        summary: "dense night operations console · amber focus, teal state",
        tree_width: 0.16,
        editor_height: 0.42,
        zebra: false,
        row_numbers: true,
        casual: true,
        compact: true,
        chrome: "plain",
    },
    Design {
        name: "atrium",
        label: "Atrium",
        summary: "daylight workspace · porcelain, ink and cobalt",
        tree_width: 0.24,
        editor_height: 0.50,
        zebra: true,
        row_numbers: true,
        casual: true,
        compact: false,
        chrome: "rounded",
    },
    Design {
        name: "velvet",
        label: "Velvet",
        summary: "editor-first night studio · aubergine, coral and mint",
        tree_width: 0.22,
        editor_height: 0.58,
        zebra: false,
        row_numbers: false,
        casual: false,
        compact: false,
        chrome: "double",
    },
];

/// Look up a design by name, case-insensitively.
pub fn get(name: &str) -> Option<&'static Design> {
    let wanted = name.trim().to_ascii_lowercase();
    DESIGNS.iter().find(|design| design.name == wanted)
}

/// Short list for command status output.
pub fn names() -> String {
    DESIGNS
        .iter()
        .map(|design| design.name)
        .collect::<Vec<_>>()
        .join(" | ")
}

impl Design {
    pub fn theme(&self) -> Theme {
        let mut theme = Theme::builtin(self.name);
        theme.chrome = self.chrome.to_owned();
        theme
    }

    /// Apply the design's layout preset, restoring a maximized pane first so
    /// the new proportions are immediately visible.
    pub fn apply_layout(&self, layout: &mut LayoutState) {
        layout.tree_width = self.tree_width;
        layout.editor_height = self.editor_height;
        layout.maximized = None::<Pane>;
        layout.compact = self.compact;
    }

    /// True when the current theme and layout settings match this complete preset.
    pub fn matches(
        &self,
        theme_name: &str,
        layout: &LayoutState,
        zebra: bool,
        row_numbers: bool,
        casual: bool,
    ) -> bool {
        theme_name == self.name
            && layout.tree_width == self.tree_width
            && layout.editor_height == self.editor_height
            && layout.compact == self.compact
            && zebra == self.zebra
            && row_numbers == self.row_numbers
            && casual == self.casual
    }
}

/// Return the design direction whose complete preset matches the current state.
pub fn active(
    theme_name: &str,
    layout: &LayoutState,
    zebra: bool,
    row_numbers: bool,
    casual: bool,
) -> Option<&'static Design> {
    DESIGNS
        .iter()
        .find(|design| design.matches(theme_name, layout, zebra, row_numbers, casual))
}

#[cfg(test)]
mod tests {
    use super::{DESIGNS, active, get, names};
    use crate::layout::{LayoutState, Pane};

    #[test]
    fn exposes_three_distinct_directions() {
        assert_eq!(DESIGNS.len(), 3);
        assert_eq!(names(), "beacon | atrium | velvet");
        assert!(get(" BEACON ").is_some());
        assert!(get("missing").is_none());
        for (index, design) in DESIGNS.iter().enumerate() {
            assert!(DESIGNS[..index].iter().all(|other| {
                other.tree_width != design.tree_width || other.editor_height != design.editor_height
            }));
        }
    }

    #[test]
    fn apply_layout_sets_proportions_and_unmaximizes() {
        let design = get("velvet").expect("velvet design");
        let mut layout = LayoutState {
            maximized: Some(Pane::Tree),
            ..Default::default()
        };
        design.apply_layout(&mut layout);
        assert_eq!(layout.tree_width, 0.22);
        assert_eq!(layout.editor_height, 0.58);
        assert_eq!(layout.maximized, None);
        assert!(!layout.compact);
        let beacon = get("beacon").expect("beacon design");
        beacon.apply_layout(&mut layout);
        assert!(layout.compact);
    }

    #[test]
    fn active_requires_theme_and_every_preset_field_to_match() {
        let atrium = get("atrium").expect("atrium design");
        let layout = LayoutState {
            tree_width: atrium.tree_width,
            editor_height: atrium.editor_height,
            compact: atrium.compact,
            ..Default::default()
        };
        assert_eq!(
            active("atrium", &layout, atrium.zebra, true, true).map(|d| d.name),
            Some("atrium")
        );
        assert!(active("atrium", &layout, false, true, true).is_none());
        assert!(active("atrium", &layout, atrium.zebra, false, true).is_none());
        assert!(active("atrium", &layout, atrium.zebra, true, false).is_none());
        let mut wrong_layout = layout;
        wrong_layout.compact = !atrium.compact;
        assert!(active("atrium", &wrong_layout, atrium.zebra, true, true).is_none());
        assert!(active("beacon", &layout, atrium.zebra, true, true).is_none());
    }
}
