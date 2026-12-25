//! Help screen generated from the keymap plus the app-level bindings.

use crate::theme::Theme;
use pgx_edit::keymap::{GlobalKeymap, Key, Keymap};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

/// One help row: key sequence and description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpRow {
    pub keys: String,
    pub description: String,
}

/// Build help rows from the editor keymap plus global bindings.
///
/// App-level rows are resolved from `global`, so remapped shortcuts show
/// their current keys in the help screen and Markdown export.
pub fn rows(keymap: &Keymap) -> Vec<HelpRow> {
    rows_with_global(keymap, &GlobalKeymap::default())
}

/// Build help rows using the live editor and global keymaps.
pub fn rows_with_global(keymap: &Keymap, global: &GlobalKeymap) -> Vec<HelpRow> {
    let g = GlobalHelp::new(global);
    rows_with_help(keymap, &g)
}

fn rows_with_help(keymap: &Keymap, g: &GlobalHelp) -> Vec<HelpRow> {
    let mut rows: Vec<HelpRow> = vec![
        row(
            &g.prefixed("global.space-prefix", "space.run-selection"),
            "run selection",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.run-buffer"),
            "run buffer",
        ),
        row(
            &g.id_text("global.space-prefix"),
            "which-key menu (Ctrl-Space while typing)",
        ),
        row(&g.run_label(), "run selection"),
        row(
            &format!("{} / i (casual)", g.id_text("global.enter")),
            "start editing; Esc returns to idle",
        ),
        row(
            &g.prefixed_group(
                "global.pane-prefix",
                &["pane.tree", "pane.results", "pane.editor"],
                "/",
            ),
            "focus pane",
        ),
        row(
            &g.scroll_label(),
            "scroll wide lines horizontally; tree ←/→, results h/l",
        ),
        row(
            &format!(
                "{} / {}",
                g.prefixed_group("global.pane-prefix", &["pane.toggle-maximize"], "/"),
                g.prefixed_group("global.space-prefix", &["space.toggle-maximize"], "/")
            ),
            "maximize / restore pane",
        ),
        row(
            &format!(
                "{} / {}",
                g.id_text("global.focus-next"),
                g.id_text("global.focus-prev")
            ),
            "next / previous pane",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.sql-editor"),
            "query page (editor)",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.sql-tree"),
            "schema tree",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.schema-map"),
            "schema graph (tab)",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.history"),
            "history page",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.snippets"),
            "snippets picker",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.export-csv"),
            "export CSV",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.pager-open"),
            "pager",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.connections"),
            "connections page",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.settings"),
            "settings page",
        ),
        row(&g.page_shortcut(), "switch page"),
        row(
            &format!(
                "{} (conn.)",
                g.group(
                    &[
                        "connections.connect",
                        "connections.new",
                        "connections.edit",
                        "connections.delete"
                    ],
                    "/"
                )
            ),
            "connect / new / edit / delete connection",
        ),
        row(
            &format!(
                "{} (conn.)",
                g.group(
                    &[
                        "connections.duplicate",
                        "connections.rename",
                        "connections.test",
                        "connections.copy-handle"
                    ],
                    "/"
                )
            ),
            "duplicate / rename / test / copy connection handle",
        ),
        row(
            ":export / :copywizard",
            "export dialog / CSV import-export wizard",
        ),
        row(
            ":snippets manage / :keymap / :macro",
            "snippet manager / keymap editor / macro manager",
        ),
        row(":diff <a> <b>", "schema diff between two connections"),
        row(
            ":schema export file.svg",
            "export schema diagram as SVG or text",
        ),
        row(
            "y/n (dangerous SQL)",
            "confirm or cancel dangerous statement dialog",
        ),
        row(
            &format!("{} (connecting)", g.id_text("connecting.cancel")),
            "cancel background connection attempt",
        ),
        row(
            &format!("{} (results)", g.id_text("grid.sort-reset")),
            "restore original row order after sort",
        ),
        row(
            &format!("{} (results)", g.id_text("grid.collapse")),
            "fold / unfold active result block",
        ),
        row(
            &format!(
                "{} (pager)",
                g.group(&["pager.toggle-regex", "pager.toggle-case"], "/")
            ),
            "toggle regex / case-sensitive pager search",
        ),
        row(
            &format!(
                "{} (results)",
                g.group(&["grid.result-prev", "grid.result-next"], " / ")
            ),
            "previous / next result set (panel when single)",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.toggle-expanded"),
            "toggle expanded",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.tab-new"),
            "new tab",
        ),
        row(
            &g.prefixed("global.space-prefix", "space.tab-close"),
            "close tab",
        ),
        row(&g.space_tabs(), "switch to an existing tab"),
        row("Ctrl-x", "completion"),
        row(&g.id_text("global.picker-commands"), "command palette"),
        row(&g.id_text("global.command-mode"), "command mode"),
        row(&g.id_text("global.quit"), "quit"),
        row("Esc", "close overlay / back to SQL"),
        row(&g.id_text("global.help"), "this help"),
    ];
    rows.extend(keymap.all_bindings().into_iter().map(|(keys, command)| {
        row(
            &keys.iter().map(key_label).collect::<Vec<_>>().join(" "),
            command_label(&command),
        )
    }));
    rows
}

struct GlobalHelp {
    entries: Vec<(String, Vec<Key>)>,
}

impl GlobalHelp {
    fn new(global: &GlobalKeymap) -> Self {
        Self {
            entries: global.bindings(),
        }
    }

    fn seqs(&self, id: &str) -> Vec<&[Key]> {
        self.entries
            .iter()
            .filter(|(name, _)| name == id)
            .map(|(_, seq)| seq.as_slice())
            .collect()
    }

    fn first_seq(&self, id: &str) -> Option<&[Key]> {
        self.seqs(id).into_iter().next()
    }

    fn id_text(&self, id: &str) -> String {
        let labels: Vec<String> = self.seqs(id).iter().map(|seq| seq_label(seq)).collect();
        join_or_unbound(&labels, " / ")
    }

    fn prefixed(&self, prefix_id: &str, id: &str) -> String {
        let Some(prefix) = self.first_seq(prefix_id) else {
            return "—".into();
        };
        let mut labels = Vec::new();
        for seq in self.seqs(id) {
            let mut combined = prefix.to_vec();
            combined.extend_from_slice(seq);
            labels.push(seq_label(&combined));
        }
        join_or_unbound(&labels, " / ")
    }

    fn prefixed_group(&self, prefix_id: &str, ids: &[&str], sep: &str) -> String {
        let prefix = self
            .first_seq(prefix_id)
            .map(seq_label)
            .unwrap_or_else(|| "?".into());
        let mut parts = Vec::new();
        for id in ids {
            let labels: Vec<String> = self.seqs(id).iter().map(|seq| seq_label(seq)).collect();
            if !labels.is_empty() {
                parts.push(labels.join(sep));
            }
        }
        if parts.is_empty() {
            format!("{prefix} ?")
        } else {
            format!("{prefix} {}", parts.join(sep))
        }
    }

    fn group(&self, ids: &[&str], sep: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        for id in ids {
            for label in self.seqs(id).iter().map(|seq| seq_label(seq)) {
                if !parts.contains(&label) {
                    parts.push(label);
                }
            }
        }
        join_or_unbound(&parts, sep)
    }

    fn page_shortcut(&self) -> String {
        let labels: Vec<String> = (1..=5)
            .filter_map(|index| {
                self.first_seq(&format!("global.page-{index}"))
                    .map(seq_label)
            })
            .collect();
        if labels.len() == 5
            && labels
                .iter()
                .enumerate()
                .all(|(index, label)| label == &format!("Alt-{}", index + 1))
        {
            "Alt-1..5".into()
        } else {
            join_or_unbound(&labels, " / ")
        }
    }

    fn space_tabs(&self) -> String {
        let Some(prefix) = self.first_seq("global.space-prefix").map(seq_label) else {
            return "—".into();
        };
        let digits: Vec<String> = (1..=9)
            .map(|index| {
                self.first_seq(&format!("space.tab-{index}"))
                    .map(seq_label)
                    .unwrap_or_else(|| format!("{index}"))
            })
            .collect();
        if digits
            .iter()
            .enumerate()
            .all(|(index, label)| label == &(index + 1).to_string())
        {
            format!("{prefix} 1-9")
        } else {
            digits
                .into_iter()
                .map(|label| format!("{prefix} {label}"))
                .collect::<Vec<_>>()
                .join(" / ")
        }
    }

    fn run_label(&self) -> String {
        let labels: Vec<String> = self
            .seqs("global.run")
            .iter()
            .map(|seq| seq_label(seq))
            .collect();
        if labels == ["Ctrl-Enter", "Alt-Enter"] {
            "Alt-Enter".into()
        } else {
            join_or_unbound(&labels, " / ")
        }
    }

    fn scroll_keys(&self) -> String {
        let left = self.id_text("global.scroll-left");
        let right = self.id_text("global.scroll-right");
        if left == "Shift-Left" && right == "Shift-Right" {
            "Shift ←/→".into()
        } else {
            format!("{left} / {right}")
        }
    }

    fn scroll_label(&self) -> String {
        format!("{} (editor)", self.scroll_keys())
    }

    fn grid_move_label(&self) -> String {
        let left: Vec<String> = self
            .seqs("grid.move-left")
            .iter()
            .map(|seq| seq_label(seq))
            .collect();
        let right: Vec<String> = self
            .seqs("grid.move-right")
            .iter()
            .map(|seq| seq_label(seq))
            .collect();
        if left == ["h", "Left"] && right == ["l", "Right"] {
            "h/l / ←/→".into()
        } else {
            format!(
                "{} / {}",
                join_or_unbound(&left, "/"),
                join_or_unbound(&right, "/")
            )
        }
    }
}

fn join_or_unbound(labels: &[String], sep: &str) -> String {
    if labels.is_empty() {
        "—".into()
    } else {
        labels.join(sep)
    }
}

fn global_key_label(key: &Key) -> String {
    match key {
        Key::Char(' ') => "Space".into(),
        Key::Ctrl(' ') => "Ctrl-Space".into(),
        _ => key_label(key),
    }
}

fn seq_label(seq: &[Key]) -> String {
    seq.iter()
        .map(global_key_label)
        .collect::<Vec<_>>()
        .join(" ")
}

fn pad_right(text: &str, width: usize) -> String {
    let mut out = text.to_owned();
    let used = UnicodeWidthStr::width(text);
    if used < width {
        out.push_str(&" ".repeat(width - used));
    }
    out
}

/// Align descriptions to the widest key label, leaving room for descriptions
/// even in narrow terminals.
fn key_column_width(rows: &[HelpRow], area: Rect) -> usize {
    let widest = rows
        .iter()
        .map(|row| UnicodeWidthStr::width(row.keys.as_str()))
        .max()
        .unwrap_or(16)
        .max(16);
    widest.min(usize::from(area.width).saturating_sub(12).max(12))
}

fn row(keys: &str, description: &str) -> HelpRow {
    HelpRow {
        keys: keys.to_owned(),
        description: description.to_owned(),
    }
}

fn key_label(key: &pgx_edit::keymap::Key) -> String {
    use pgx_edit::keymap::Key;
    match key {
        Key::Char(ch) => ch.to_string(),
        Key::Ctrl(ch) => format!("Ctrl-{ch}"),
        Key::CtrlBackspace => "Ctrl-Backspace".into(),
        Key::CtrlDelete => "Ctrl-Delete".into(),
        Key::Alt(ch) => format!("Alt-{ch}"),
        Key::Enter => "Enter".into(),
        Key::Tab => "Tab".into(),
        Key::BackTab => "Shift-Tab".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Esc => "Esc".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::ShiftLeft => "Shift-Left".into(),
        Key::ShiftRight => "Shift-Right".into(),
        Key::CtrlEnter => "Ctrl-Enter".into(),
        Key::AltEnter => "Alt-Enter".into(),
        Key::F12 => "F12".into(),
    }
}

fn command_label(command: &pgx_edit::command::Command) -> &'static str {
    use pgx_edit::{command::Command, mode::Mode, operator::Operator};
    match command {
        Command::Motion(_) => "move / extend selection",
        Command::Operator(op) => match op {
            Operator::Delete => "delete",
            Operator::Change => "change",
            Operator::Yank => "yank",
            Operator::Paste => "paste after",
            Operator::PasteBefore => "paste before",
            Operator::Indent => "indent",
            Operator::Outdent => "outdent",
            Operator::SwapCase => "swap case",
        },
        Command::Mode(Mode::Select) => "select mode",
        Command::Mode(Mode::Normal) => "normal mode",
        Command::Mode(Mode::Insert) => "insert mode",
        Command::InsertBefore => "insert before",
        Command::InsertAfter => "insert after",
        Command::InsertLineStart => "insert at line start",
        Command::InsertLineEnd => "insert at line end",
        Command::OpenBelow => "open line below",
        Command::OpenAbove => "open line above",
        Command::Undo => "undo",
        Command::Redo => "redo",
        Command::AwaitChar(_) => "wait for char",
        Command::InsertText(_) => "insert text",
        Command::DeleteBackward => "delete backward",
        Command::DeleteForward => "delete forward",
        Command::DeleteWordBackward => "delete word backward",
        Command::DeleteWordForward => "delete word forward",
        Command::DeleteLine => "delete line",
        Command::ClearEditor => "clear editor",
        Command::SearchStart => "search",
        Command::SearchNext => "next match",
        Command::SearchPrev => "prev match",
    }
}

/// Filter help rows by all whitespace-separated tokens (keys or description).
pub fn filter_rows(rows: &[HelpRow], query: &str) -> Vec<HelpRow> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.to_lowercase())
        .collect();
    if terms.is_empty() {
        return rows.to_vec();
    }
    rows.iter()
        .filter(|row| {
            let haystack = format!("{} {}", row.keys, row.description).to_lowercase();
            terms.iter().all(|term| haystack.contains(term))
        })
        .cloned()
        .collect()
}

/// Markdown keymap reference for saving/sharing.
pub fn markdown(keymap: &Keymap) -> String {
    let mut out = String::from("# pgx keymap\n\n");
    for row in rows(keymap) {
        out.push_str(&format!("- **{}** — {}\n", row.keys, row.description));
    }
    out
}

/// Help overlay tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HelpTab {
    #[default]
    Keys,
    Commands,
    Schema,
    Cheat,
}

impl HelpTab {
    pub const ALL: [HelpTab; 4] = [
        HelpTab::Keys,
        HelpTab::Commands,
        HelpTab::Schema,
        HelpTab::Cheat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HelpTab::Keys => "Keys",
            HelpTab::Commands => "Commands",
            HelpTab::Schema => "Schema",
            HelpTab::Cheat => "Cheat",
        }
    }

    pub fn next(self) -> Self {
        match self {
            HelpTab::Keys => HelpTab::Commands,
            HelpTab::Commands => HelpTab::Schema,
            HelpTab::Schema => HelpTab::Cheat,
            HelpTab::Cheat => HelpTab::Keys,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            HelpTab::Keys => HelpTab::Cheat,
            HelpTab::Commands => HelpTab::Keys,
            HelpTab::Schema => HelpTab::Commands,
            HelpTab::Cheat => HelpTab::Schema,
        }
    }
}

/// Help rows for a specific tab.
pub fn rows_for_tab(keymap: &Keymap, tab: HelpTab) -> Vec<HelpRow> {
    let g = GlobalHelp::new(&GlobalKeymap::default());
    rows_for_tab_impl(keymap, &g, tab)
}

/// Help rows for a specific tab using the live editor and global keymaps.
pub fn rows_for_tab_with_global(
    keymap: &Keymap,
    global: &GlobalKeymap,
    tab: HelpTab,
) -> Vec<HelpRow> {
    let g = GlobalHelp::new(global);
    rows_for_tab_impl(keymap, &g, tab)
}

fn rows_for_tab_impl(keymap: &Keymap, g: &GlobalHelp, tab: HelpTab) -> Vec<HelpRow> {
    match tab {
        HelpTab::Keys => rows_with_help(keymap, g),
        HelpTab::Commands => vec![
            row(":run [all]", "run selection / statement / whole buffer"),
            row(":cancel", "cancel the running query"),
            row(":connect <url>", "reconnect using a URL/keyword string"),
            row(
                ":export <fmt> [path]",
                "export active results (csv/tsv/json/md/sql)",
            ),
            row(
                ":open [path]",
                "load a SQL file; no path opens recent files",
            ),
            row(":write [path]", "write editor buffer to disk"),
            row(":runfile <path>", "open a SQL file and run it"),
            row(":recent", "reopen a recent SQL file"),
            row(":rename <name>", "rename the active editor tab"),
            row(":format", "format SQL in the active buffer"),
            row(
                ":replace <a> <b>",
                "literal replace all; :set regex on for regex",
            ),
            row(":snippet [add|del|list]", "manage snippets"),
            row(
                ":theme <name> | :themes",
                "switch theme or open live gallery",
            ),
            row(
                ":design [name] | :designs",
                "choose a design direction (beacon/atrium/velvet)",
            ),
            row(
                ":set <key> <value>",
                "toggle settings (regex, wrap, ws, casual...)",
            ),
            row(":plans", "browse saved EXPLAIN plans"),
            row(":lineage", "show tables/columns touched by current SQL"),
            row(
                ":commit-edits / :rollback-edits",
                "apply or discard staged cell edits",
            ),
            row(":help export [path]", "write this reference as Markdown"),
        ],
        HelpTab::Schema => vec![
            row(
                &format!(
                    "{} / {}",
                    g.id_text("global.page-5"),
                    g.prefixed("global.space-prefix", "space.schema-map")
                ),
                "schema graph tab",
            ),
            row(
                &g.prefixed("global.space-prefix", "space.sql-tree"),
                "focus schema tree",
            ),
            row(
                &format!("{} (graph)", g.id_text("schema-map.open-tree")),
                "open selected table in tree",
            ),
            row(
                &format!("{} (graph)", g.id_text("schema-map.cycle-focus")),
                "cycle focus: all / connected / schema",
            ),
            row(
                &format!("{} (graph)", g.id_text("schema-map.toggle-layout")),
                "toggle layered / compact layout",
            ),
            row(
                &format!("{} (graph)", g.id_text("schema-map.edge-labels")),
                "toggle relation labels",
            ),
            row(
                &format!("{} (graph)", g.id_text("schema-map.fit")),
                "fit graph to viewport",
            ),
            row(
                &format!("{} (graph)", g.id_text("schema-map.filter-start")),
                "filter tables",
            ),
            row("; / ' (psql)", "\\dt, \\d name, \\dn, \\df, etc."),
            row(
                &g.group(&["tree.refresh", "schema-map.refresh"], "/"),
                "refresh schema tree and graph",
            ),
        ],
        HelpTab::Cheat => vec![
            row(
                &g.page_shortcut(),
                "Query / History / Connections / Settings / Schema",
            ),
            row(
                &g.prefixed_group(
                    "global.pane-prefix",
                    &["pane.tree", "pane.results", "pane.editor"],
                    "/",
                ),
                "focus sidebar / results / editor",
            ),
            row(
                &format!(
                    "{} / {}",
                    g.id_text("global.focus-next"),
                    g.id_text("global.focus-prev")
                ),
                "cycle pane focus",
            ),
            row(
                &g.first_seq("global.space-prefix")
                    .map(seq_label)
                    .unwrap_or_else(|| "—".into()),
                "which-key menu (Ctrl-Space while typing)",
            ),
            row(&g.run_label(), "run selection or statement"),
            row(&g.id_text("global.picker-commands"), "command palette"),
            row("Ctrl-x", "completion popup"),
            row(&g.scroll_keys(), "horizontal scroll editor"),
            row(&g.grid_move_label(), "move result columns (scrolls view)"),
            row(&g.id_text("grid.inspect"), "inspect result cell"),
            row(
                &g.group(&["grid.copy-cell", "grid.copy-row"], " / "),
                "copy cell / row",
            ),
            row("Esc", "close overlay / back"),
        ],
    }
}

/// Complete Markdown reference (all help tabs).
pub fn markdown_all(keymap: &Keymap) -> String {
    let g = GlobalHelp::new(&GlobalKeymap::default());
    markdown_with_help(keymap, &g)
}

/// Complete Markdown reference using the live editor and global keymaps.
pub fn markdown_all_with_global(keymap: &Keymap, global: &GlobalKeymap) -> String {
    let g = GlobalHelp::new(global);
    markdown_with_help(keymap, &g)
}

fn markdown_with_help(keymap: &Keymap, g: &GlobalHelp) -> String {
    let mut out = String::from("# pgx reference\n\n");
    for tab in HelpTab::ALL {
        out.push_str(&format!("## {}\n\n", tab.label()));
        for row in rows_for_tab_impl(keymap, g, tab) {
            out.push_str(&format!("- **{}** — {}\n", row.keys, row.description));
        }
        out.push('\n');
    }
    out
}

/// Render help with tab strip and live search filter.
pub fn render_tab(
    frame: &mut Frame<'_>,
    area: Rect,
    rows: &[HelpRow],
    tab: HelpTab,
    filter: &str,
    searching: bool,
    theme: &Theme,
) {
    render_tab_scrolled(frame, area, rows, tab, filter, searching, 0, theme);
}

/// Render help with an explicit total-scroll offset for the scrollbar.
#[allow(clippy::too_many_arguments)]
pub fn render_tab_scrolled(
    frame: &mut Frame<'_>,
    area: Rect,
    rows: &[HelpRow],
    tab: HelpTab,
    filter: &str,
    searching: bool,
    offset: usize,
    theme: &Theme,
) {
    let visible = area.height.saturating_sub(2) as usize;
    let key_width = key_column_width(rows, area);
    let lines: Vec<Line> = rows
        .iter()
        .skip(offset)
        .take(visible)
        .map(|row| {
            Line::from(vec![
                Span::styled(
                    format!(" {} ", pad_right(&row.keys, key_width)),
                    Style::new().fg(theme.accent_text()),
                ),
                Span::styled(row.description.clone(), Style::new().fg(theme.foreground())),
            ])
        })
        .collect();
    let tabs = HelpTab::ALL
        .iter()
        .map(|candidate| {
            if *candidate == tab {
                format!("[{}]", candidate.label())
            } else {
                candidate.label().to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let title = if searching {
        format!(" pgx help {tabs} · /{filter}▌ ")
    } else if !filter.is_empty() {
        format!(" pgx help {tabs} · /{filter} · {} matches ", rows.len())
    } else {
        format!(" pgx help {tabs} · Tab switch · / search ")
    };
    frame.render_widget(Clear, area);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title(title)
            .style(Style::new().fg(theme.foreground()).bg(theme.background()))
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
    crate::scroll::render_vertical(frame, area, offset, visible, rows.len(), theme);
}

#[cfg(test)]
mod tests {
    use super::rows;
    use crate::theme::Theme;
    use pgx_edit::keymap::Keymap;

    #[test]
    fn markdown_all_and_tabs_cover_all_sections() {
        use super::{HelpTab, markdown_all, render_tab, rows_for_tab};
        use crate::testing::render_to_string;
        let keymap = Keymap::normal();
        let commands = rows_for_tab(&keymap, HelpTab::Commands);
        assert!(commands.iter().any(|r| r.keys.contains(":runfile")));
        let markdown = markdown_all(&keymap);
        for tab in HelpTab::ALL {
            assert!(
                markdown.contains(&format!("## {}", tab.label())),
                "{markdown}"
            );
        }
        let rendered = render_to_string(80, 10, |frame| {
            render_tab(
                frame,
                frame.area(),
                &commands,
                HelpTab::Commands,
                "",
                false,
                &Theme::default(),
            );
        });
        assert!(rendered.contains("[Commands]"), "{rendered}");
        assert!(rendered.contains("Keys"), "{rendered}");
    }

    #[test]
    fn includes_app_and_keymap_rows() {
        let rows = rows(&Keymap::normal());
        assert!(rows.iter().any(|r| r.keys == "Space r"));
        assert!(rows.iter().any(|r| r.description == "undo"));
        let filtered = super::filter_rows(&rows, "pane maximize");
        assert!(
            filtered
                .iter()
                .any(|row| row.description.contains("maximize"))
        );
        assert!(super::filter_rows(&rows, "zzzz-no-match").is_empty());
        let markdown = super::markdown(&Keymap::normal());
        assert!(markdown.starts_with("# pgx keymap"));
        assert!(markdown.contains("**Space r**"));
        // Every keymap binding appears.
        assert!(rows.len() > Keymap::normal().all_bindings().len());
    }

    #[test]
    fn rows_reflect_global_keymap_remaps() {
        use super::{
            HelpTab, markdown_all_with_global, rows_for_tab_with_global, rows_with_global,
        };
        use pgx_edit::keymap::{GlobalKeymap, Key};
        let global = GlobalKeymap::new(&[
            ("global.quit".into(), vec![Key::Ctrl('q')]),
            ("space.run-selection".into(), vec![Key::F12]),
            ("global.pane-prefix".into(), vec![Key::Alt('w')]),
            ("grid.sort-reset".into(), vec![Key::Alt('s')]),
        ]);
        let keymap = Keymap::normal();
        let rows = rows_with_global(&keymap, &global);
        assert!(
            rows.iter()
                .any(|r| r.keys == "Ctrl-q" && r.description == "quit")
        );
        assert!(
            rows.iter()
                .any(|r| r.keys == "Space F12" && r.description == "run selection")
        );
        assert!(
            rows.iter()
                .any(|r| r.keys == "Alt-w h/j/k/l" && r.description == "focus pane")
        );
        assert!(rows.iter().any(|r| r.keys == "Alt-s (results)"));
        assert!(!rows.iter().any(|r| r.keys == "Space r"));
        let markdown = markdown_all_with_global(&keymap, &global);
        assert!(markdown.contains("**Ctrl-q**"));
        assert!(markdown.contains("**Space F12**"));
        let cheat = rows_for_tab_with_global(&keymap, &global, HelpTab::Cheat);
        assert!(cheat.iter().any(|r| r.keys == "Alt-w h/j/k/l"));
        let schema = rows_for_tab_with_global(&keymap, &global, HelpTab::Schema);
        assert!(schema.iter().any(|r| r.description == "schema graph tab"));
    }

    #[test]
    fn no_empty_descriptions() {
        for row in rows(&Keymap::normal()) {
            assert!(
                !row.description.is_empty(),
                "empty description for {}",
                row.keys
            );
            assert!(!row.keys.is_empty());
        }
    }

    #[test]
    fn render_aligns_wide_key_column() {
        use super::{HelpTab, render_tab};
        let rows = vec![
            super::HelpRow {
                keys: "中".into(),
                description: "desc1".into(),
            },
            super::HelpRow {
                keys: "ab".into(),
                description: "desc2".into(),
            },
        ];
        let backend = ratatui::backend::TestBackend::new(40, 4);
        let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
        terminal
            .draw(|frame| {
                render_tab(
                    frame,
                    frame.area(),
                    &rows,
                    HelpTab::Keys,
                    "",
                    false,
                    &Theme::default(),
                );
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        // Inner starts at x=1; " {key:<16} " is 18 cells, so descriptions
        // start at x=19 for both ASCII and CJK keys.
        assert_eq!(buffer[(19, 1)].symbol(), "d");
        assert_eq!(buffer[(19, 2)].symbol(), "d");
    }
}
