//! App-level TUI tests: drive the real state reducer, event mapping and draw
//! function one cycle at a time against ratatui's `TestBackend`.

use crate::{
    action::{Action, AppState, Mode},
    draw, event,
};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use pgx_db::{
    catalog::{NodeKind, make_node},
    config::ConnectionConfig,
    exec::{DbConnection, DbEvent},
    history::HistoryEntry,
    meta::Vars,
    result::ResultSet,
    snippets::{Snippet, Snippets},
};
use pgx_edit::editor::EditorState;
use pgx_ui::{
    layout::{LayoutRects, Pane, compute},
    pages::{CONN_SAVE_ROW, Page, SETTING_COUNT},
};
use proptest::prelude::*;
use ratatui::{Terminal, backend::TestBackend, layout::Rect, style::Color};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Continue,
    Quit,
}

struct Harness {
    app: AppState,
    term: Terminal<TestBackend>,
    cycle: usize,
    clipboard: Option<String>,
}

impl Harness {
    fn new(mut app: AppState, width: u16, height: u16) -> Self {
        let term = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
        app.term_size = (width, height);
        let mut harness = Self {
            app,
            term,
            cycle: 0,
            clipboard: None,
        };
        harness.tick();
        harness
    }

    fn default_at(width: u16, height: u16) -> Self {
        Self::new(isolated_app(), width, height)
    }

    /// One full production cycle: map the event to actions, reduce them, draw.
    fn send(&mut self, ev: Event) -> Control {
        self.cycle += 1;
        if let Event::Resize(width, height) = ev {
            self.term.backend_mut().resize(width, height);
        }
        let size = self.term.size().expect("terminal size");
        self.app.term_size = (size.width, size.height);
        let area = Rect::new(0, 0, size.width, size.height);
        let rects = compute(area, &self.app.layout);
        let click = match &ev {
            Event::Mouse(mouse)
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) =>
            {
                Some((mouse.column, mouse.row))
            }
            _ => None,
        };
        let actions = match &ev {
            Event::Key(key) if key.kind != KeyEventKind::Press => Vec::new(),
            Event::Key(_) | Event::Mouse(_) | Event::Resize(_, _) | Event::Paste(_) => {
                event::from_event(ev.clone(), &self.app, &rects, (size.width, size.height))
            }
            _ => Vec::new(),
        };
        for action in actions {
            if matches!(action, Action::ForcePanic) {
                panic!("forced panic test at cycle {}", self.cycle);
            }
            self.app.reduce(action);
        }
        if let Some((column, row)) = click {
            let repeated = self.app.last_click.is_some_and(|(at, x, y)| {
                at.elapsed() < Duration::from_millis(400) && x == column && y == row
            });
            self.app.last_click = if repeated {
                None
            } else {
                Some((Instant::now(), column, row))
            };
        }
        // The main loop drains only explicit copy requests; normal cursor
        // movement must not touch the clipboard.
        if let Some(text) = self.app.pending_clipboard.take() {
            self.clipboard = Some(text);
        }
        self.finish_cycle();
        if self.app.quit {
            Control::Quit
        } else {
            Control::Continue
        }
    }

    fn finish_cycle(&mut self) {
        if self.app.toasts.tick() {
            self.app.dirty = true;
        }
        self.term
            .draw(|frame| draw(frame, &self.app))
            .expect("draw failed");
        self.check_invariants();
    }

    fn key(&mut self, code: KeyCode) -> &mut Self {
        self.key_mod(code, KeyModifiers::NONE)
    }

    fn key_mod(&mut self, code: KeyCode, modifiers: KeyModifiers) -> &mut Self {
        let key = KeyEvent::new_with_kind(code, modifiers, KeyEventKind::Press);
        self.send(Event::Key(key));
        self
    }

    fn ctrl(&mut self, ch: char) -> &mut Self {
        self.key_mod(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    fn alt(&mut self, ch: char) -> &mut Self {
        self.key_mod(KeyCode::Char(ch), KeyModifiers::ALT)
    }

    fn text(&mut self, text: &str) -> &mut Self {
        for ch in text.chars() {
            self.key(KeyCode::Char(ch));
        }
        self
    }

    fn paste(&mut self, text: &str) -> &mut Self {
        self.send(Event::Paste(text.into()));
        self
    }

    fn tick(&mut self) -> &mut Self {
        self.cycle += 1;
        self.app.reduce(Action::Tick);
        self.finish_cycle();
        self
    }

    fn resize(&mut self, width: u16, height: u16) -> &mut Self {
        self.send(Event::Resize(width, height));
        self
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) -> &mut Self {
        self.send(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }));
        self
    }

    fn left_click(&mut self, column: u16, row: u16) -> &mut Self {
        self.mouse(MouseEventKind::Down(MouseButton::Left), column, row)
    }

    fn rects(&self) -> LayoutRects {
        let size = self.term.size().expect("terminal size");
        compute(Rect::new(0, 0, size.width, size.height), &self.app.layout)
    }

    fn screen(&self) -> String {
        let buffer = self.term.backend().buffer();
        let mut out = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                let index = y as usize * buffer.area.width as usize + x as usize;
                let symbol = buffer.content[index].symbol();
                out.push_str(symbol);
                let width = unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                x += width;
            }
            out.push('\n');
        }
        out
    }

    fn expect_text(&self, needle: &str) -> &Self {
        assert!(
            self.screen().contains(needle),
            "cycle {}: expected {needle:?} on screen\n{}",
            self.cycle,
            self.screen()
        );
        self
    }

    fn expect_no_text(&self, needle: &str) -> &Self {
        assert!(
            !self.screen().contains(needle),
            "cycle {}: did not expect {needle:?}\n{}",
            self.cycle,
            self.screen()
        );
        self
    }

    fn snap(&self, label: &str) -> &Self {
        insta::assert_snapshot!(format!("{:02}_{label}", self.cycle), self.screen());
        self
    }

    fn cell(&self, x: u16, y: u16) -> &ratatui::buffer::Cell {
        let buffer = self.term.backend().buffer();
        assert!(
            x < buffer.area.width && y < buffer.area.height,
            "cycle {}: cell ({x},{y}) outside {}x{}",
            self.cycle,
            buffer.area.width,
            buffer.area.height
        );
        &buffer[(x, y)]
    }

    fn fg_at(&self, x: u16, y: u16) -> Color {
        self.cell(x, y).fg
    }

    fn bg_at(&self, x: u16, y: u16) -> Color {
        self.cell(x, y).bg
    }

    fn has_fg(&self, color: Color) -> bool {
        let buffer = self.term.backend().buffer();
        (0..buffer.area.height).any(|y| (0..buffer.area.width).any(|x| buffer[(x, y)].fg == color))
    }

    fn has_colors(&self, fg: Color, bg: Color) -> bool {
        let buffer = self.term.backend().buffer();
        (0..buffer.area.height).any(|y| {
            (0..buffer.area.width).any(|x| {
                let cell = &buffer[(x, y)];
                cell.fg == fg && cell.bg == bg
            })
        })
    }

    fn expect_fg(&self, x: u16, y: u16, color: Color, label: &str) -> &Self {
        assert_eq!(
            self.fg_at(x, y),
            color,
            "cycle {}: {label} at ({x},{y}) fg\n{}",
            self.cycle,
            self.screen()
        );
        self
    }

    fn check_invariants(&self) {
        let app = &self.app;
        let cycle = self.cycle;
        assert!(
            app.result_index < app.results.len().max(1),
            "cycle {cycle}: result index out of range"
        );
        if let Some(set) = app.results.get(app.result_index) {
            if !set.rows.is_empty() {
                assert!(
                    app.grid.row < set.rows.len(),
                    "cycle {cycle}: grid row {} >= {}",
                    app.grid.row,
                    set.rows.len()
                );
            }
            if !set.columns.is_empty() {
                assert!(
                    app.grid.col < set.columns.len(),
                    "cycle {cycle}: grid col {} >= {}",
                    app.grid.col,
                    set.columns.len()
                );
            }
            assert!(
                app.grid.top <= set.rows.len(),
                "cycle {cycle}: grid top {} > {}",
                app.grid.top,
                set.rows.len()
            );
        }
        let chars = app.editor.buffer.len_chars();
        assert!(
            app.editor.selection.anchor <= chars && app.editor.selection.head <= chars,
            "cycle {cycle}: editor selection out of range"
        );
        assert!(
            app.editor.scroll <= app.editor.buffer.line_count(),
            "cycle {cycle}: editor scroll {} > {} lines",
            app.editor.scroll,
            app.editor.buffer.line_count()
        );
        assert!(!app.tabs.is_empty(), "cycle {cycle}: no tabs");
        assert!(
            app.tabs.active < app.tabs.len(),
            "cycle {cycle}: active tab out of range"
        );
        let history_len = app.history_filtered().len();
        if history_len == 0 {
            assert_eq!(
                app.history_selected, 0,
                "cycle {cycle}: history selection with empty list"
            );
        } else {
            assert!(
                app.history_selected < history_len,
                "cycle {cycle}: history selection out of range"
            );
        }
        let conn_len = app.connections.len();
        if conn_len == 0 {
            assert_eq!(
                app.conn_selected, 0,
                "cycle {cycle}: connection selection with empty list"
            );
        } else {
            assert!(
                app.conn_selected < conn_len,
                "cycle {cycle}: connection selection out of range"
            );
        }
        assert!(
            app.settings_selected < SETTING_COUNT,
            "cycle {cycle}: settings selection out of range"
        );
        assert!(
            (0.12..=0.45).contains(&app.layout.tree_width),
            "cycle {cycle}: tree width out of range"
        );
        assert!(
            (0.25..=0.75).contains(&app.layout.editor_height),
            "cycle {cycle}: editor width out of range"
        );
        if let Some(form) = &app.conn_form {
            assert!(
                form.selected <= CONN_SAVE_ROW,
                "cycle {cycle}: connection form row out of range"
            );
        }
        if app.pager.open {
            let lines = app.pager.line_count();
            assert!(
                app.pager.top <= lines && app.pager.cursor <= lines,
                "cycle {cycle}: pager position out of range"
            );
        }
        if app.context.open {
            assert!(
                !app.context.items.is_empty() && app.context.selected < app.context.items.len(),
                "cycle {cycle}: context menu selection out of range"
            );
        }
        if !app.completion.candidates.is_empty() {
            assert!(
                app.completion.selected < app.completion.candidates.len(),
                "cycle {cycle}: completion selection out of range"
            );
        }
        let tree_rows = app.tree.visible().len();
        assert!(
            app.tree.top <= tree_rows,
            "cycle {cycle}: tree top {} > rows {}",
            app.tree.top,
            tree_rows
        );
        if app.streaming_result {
            assert!(
                app.running,
                "cycle {cycle}: streaming without running query"
            );
            assert!(
                !app.results.is_empty(),
                "cycle {cycle}: streaming without partial results"
            );
        }
        if let Some(manager) = &app.snippet_manager {
            assert!(
                manager.selected < app.snippets.snippets.len().max(1),
                "cycle {cycle}: snippet manager selection out of range"
            );
        }
    }
}

fn isolated_app() -> AppState {
    AppState {
        history_path: None,
        connections_path: None,
        ..AppState::default()
    }
}

fn fixture_sets() -> Vec<ResultSet> {
    let mut users = ResultSet::new("SELECT 3".into(), Duration::from_millis(7));
    users.columns = vec!["id".into(), "name".into(), "note".into()];
    users.rows = vec![
        vec![
            Some("1".into()),
            Some("Ada".into()),
            Some("{\"role\":\"admin\",\"active\":true}".into()),
        ],
        vec![Some("2".into()), Some("Grace".into()), None],
        vec![
            Some("3".into()),
            Some("Linus".into()),
            Some("日本語".into()),
        ],
    ];
    let mut second = ResultSet::new("SELECT 2".into(), Duration::from_millis(3));
    second.columns = vec!["x".into(), "y".into()];
    second.rows = vec![
        vec![Some("10".into()), Some("ten".into())],
        vec![Some("20".into()), Some("twenty".into())],
    ];
    vec![users, second]
}

fn database_app() -> AppState {
    let mut app = isolated_app();
    app.reduce(Action::DbEvent(DbEvent::Connected {
        label: "postgres://pgx:***@localhost:55432/pgx_test".into(),
        identity: "pgx@localhost:55432/pgx_test?sslmode=prefer".into(),
    }));
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: fixture_sets(),
        elapsed: Duration::from_millis(12),
        txn: "idle".into(),
        sql: Some("select * from users".into()),
    }));
    app
}

fn tree_app() -> AppState {
    let mut app = database_app();
    let schema = make_node(
        "public".into(),
        None,
        NodeKind::Schema,
        "public".into(),
        true,
    );
    app.reduce(Action::DbEvent(DbEvent::CatalogSchemas(vec![schema])));
    app.reduce(Action::DbEvent(DbEvent::CatalogChildren {
        parent_id: "public".into(),
        nodes: vec![
            make_node(
                "public.users".into(),
                Some("public".into()),
                NodeKind::Table,
                "users".into(),
                true,
            ),
            make_node(
                "public.orders".into(),
                Some("public".into()),
                NodeKind::View,
                "orders".into(),
                false,
            ),
        ],
    }));
    app
}

#[test]
fn initial_help_and_space_menu_cycle_by_cycle() {
    let mut h = Harness::default_at(100, 30);
    assert_eq!(h.cycle, 1);
    h.expect_text("Query")
        .expect_text("No results")
        .expect_text("NORMAL")
        .expect_text("not connected")
        .snap("initial");

    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    h.expect_text("pgx help")
        .expect_text("run selection")
        .expect_no_text("No results")
        .snap("help");

    h.key(KeyCode::Esc);
    assert!(!h.app.help_open);
    h.expect_text("No results").expect_no_text("pgx help");

    h.key(KeyCode::Char(' '));
    assert!(h.app.space_prefix);
    h.expect_text("run selection")
        .expect_text("query page")
        .expect_text("history page")
        .expect_text("settings page")
        .snap("space_menu");

    h.key(KeyCode::Esc);
    assert!(!h.app.space_prefix);
    h.expect_text("No results");
}

#[test]
fn command_theme_insert_tabs_and_quit_cycle_by_cycle() {
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char(':'));
    assert_eq!(h.app.mode, Mode::Command);
    h.expect_text("COMMAND");

    let command = "theme petrol";
    let mut typed = String::new();
    for ch in command.chars() {
        h.key(KeyCode::Char(ch));
        typed.push(ch);
        assert_eq!(h.app.command, typed);
        h.expect_text(&typed);
    }
    h.key(KeyCode::Enter);
    assert_eq!(h.app.mode, Mode::Normal);
    assert_eq!(h.app.theme_name, "petrol");
    h.expect_text("theme: petrol").expect_text("NORMAL");

    // A second command switches back so later states stay on the default theme.
    h.key(KeyCode::Char(':'))
        .text("theme vscode")
        .key(KeyCode::Enter);
    assert_eq!(h.app.theme_name, "vscode");

    // Insert a statement in Insert mode; Esc returns to Normal.
    h.key(KeyCode::Char('i'));
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    h.expect_text("INSERT");
    h.text("select 42;");
    assert!(h.app.editor.buffer.text().contains("select 42;"));
    h.expect_text("select 42");
    h.key(KeyCode::Esc);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Normal);
    h.expect_text("NORMAL");

    // Space n creates a tab, Space w closes it, Space 1 switches back.
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('n'));
    assert_eq!(h.app.tabs.len(), 2);
    assert_eq!(h.app.tabs.active, 1);
    h.expect_text("buffer 2").expect_text("tab created");
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('w'));
    assert_eq!(h.app.tabs.len(), 1);
    h.expect_text("tab closed");

    h.key(KeyCode::Char(':')).text("q").key(KeyCode::Enter);
    assert!(h.app.quit);
    assert_eq!(h.app.mode, Mode::Normal);
    h.tick();
    assert!(h.app.quit);
}

#[test]
fn connections_page_create_validate_save_and_delete() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-tui-connections-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = isolated_app();
    app.connections_path = Some(dir.join("connections.toml"));
    let mut h = Harness::new(app, 100, 30);

    h.alt('3');
    assert_eq!(h.app.page, Page::Connections);
    h.expect_text("connections")
        .expect_text("no saved connections")
        .snap("connections");

    h.key(KeyCode::Char('n'));
    assert!(h.app.conn_form.is_some());
    h.expect_text("new connection")
        .expect_text("url")
        .expect_text("save");

    h.key(KeyCode::Char('i'));
    assert!(h.app.conn_form.as_ref().is_some_and(|form| form.typing));
    let url = "postgres://ada:secret@localhost:5432/app?sslmode=require";
    let mut typed = String::new();
    for ch in url.chars() {
        h.key(KeyCode::Char(ch));
        typed.push(ch);
        let value = &h.app.conn_form.as_ref().expect("form").values[0];
        assert_eq!(value, &typed);
    }
    h.key(KeyCode::Enter);
    let form = h.app.conn_form.as_ref().expect("form");
    assert!(!form.typing);
    assert_eq!(form.values[pgx_ui::pages::CONN_NAME], "app");
    assert_eq!(form.values[pgx_ui::pages::CONN_USER], "ada");
    assert_eq!(form.values[pgx_ui::pages::CONN_PASSWORD], "secret");
    assert_eq!(form.values[pgx_ui::pages::CONN_SSL], "require");
    h.expect_text("filled fields from url");

    // Walk from the URL-parsed name row to the save row one field per cycle.
    assert_eq!(
        h.app.conn_form.as_ref().expect("form").selected,
        pgx_ui::pages::CONN_NAME
    );
    for expected in (pgx_ui::pages::CONN_NAME + 1)..=CONN_SAVE_ROW {
        h.key(KeyCode::Char('j'));
        assert_eq!(h.app.conn_form.as_ref().expect("form").selected, expected);
    }
    h.key(KeyCode::Enter);
    assert!(h.app.conn_form.is_none());
    assert_eq!(h.app.connections.len(), 1);
    assert_eq!(h.app.connections.entries()[0].name, "app");
    h.expect_text("saved app (0600)");
    h.expect_text("selected").expect_text("localhost:5432");
    assert!(dir.join("connections.toml").exists());

    // Edit mode owns the only cursor: Tab moves form fields, sidebar clicks
    // are ignored, and the saved-list selection does not move.
    h.key(KeyCode::Char('e'));
    assert!(h.app.conn_form.is_some());
    assert_eq!(h.app.focus, Pane::Results);
    let field = h.app.conn_form.as_ref().expect("form").selected;
    h.key(KeyCode::Tab);
    assert_ne!(h.app.conn_form.as_ref().expect("form").selected, field);
    assert_eq!(h.app.conn_selected, 0);
    let rects = h.rects();
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert_eq!(h.app.focus, Pane::Results);
    assert_eq!(h.app.conn_selected, 0);
    h.key(KeyCode::Esc);
    assert!(h.app.conn_form.is_none());

    // Delete needs two presses; the first only warns.
    h.key(KeyCode::Char('d'));
    assert!(h.app.conn_confirm_delete);
    assert_eq!(h.app.connections.len(), 1);
    h.expect_text("press d again to delete app");
    h.key(KeyCode::Char('d'));
    assert!(!h.app.conn_confirm_delete);
    assert_eq!(h.app.connections.len(), 0);
    h.expect_text("deleted app");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn connections_form_rejects_bad_url_and_port_without_crashing() {
    let mut h = Harness::default_at(100, 30);
    h.alt('3').key(KeyCode::Char('n')).key(KeyCode::Char('i'));
    h.text("http://not-postgres");
    h.key(KeyCode::Enter);
    assert!(h.app.conn_form.is_some());
    assert!(!h.app.status_message.is_empty());
    h.expect_text("new connection");

    // Cancel, reopen, type a manual port that is invalid, then save fails.
    h.key(KeyCode::Esc);
    assert!(h.app.conn_form.is_none());
    h.expect_text("cancelled");

    h.key(KeyCode::Char('n')).key(KeyCode::Char('i'));
    h.text("postgres://ada@localhost:99999/app");
    h.key(KeyCode::Enter);
    // URL parsing may accept/reject; either way the form must stay usable.
    assert!(h.app.conn_form.is_some());
    h.key(KeyCode::Esc);
    h.expect_text("no saved connections");
}

#[test]
fn results_grid_sort_search_inspect_expanded_and_switch_sets() {
    let mut h = Harness::new(database_app(), 140, 35);
    h.expect_text("Ada")
        .expect_text("Grace")
        .expect_text("Linus")
        .expect_text("日")
        .expect_no_text("No results")
        .snap("results_grid");

    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);
    h.expect_text("inspect");

    h.key(KeyCode::Char('j'));
    assert_eq!(h.app.grid.row, 1);
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.grid.row, 2);
    h.key(KeyCode::Char('g')).key(KeyCode::Char('g'));
    assert_eq!(h.app.grid.row, 0);

    h.key(KeyCode::Char('s'));
    assert_eq!(h.app.results[0].rows[0][0].as_deref(), Some("3"));
    h.expect_text("sorted").snap("results_sorted");

    h.key(KeyCode::Char('/'));
    assert!(h.app.grid_searching);
    let mut typed = String::new();
    for ch in "Ada".chars() {
        h.key(KeyCode::Char(ch));
        typed.push(ch);
        assert_eq!(h.app.grid.query, typed);
    }
    h.key(KeyCode::Enter);
    assert!(!h.app.grid_searching);
    assert_eq!(h.app.grid.row, 2);
    h.expect_text("1 matches");

    h.key(KeyCode::Esc);
    assert!(h.app.grid.query.is_empty());
    assert!(!h.app.grid.inspecting);

    // After sorting desc Ada is the last row, with the JSON note in column 2.
    h.key(KeyCode::Char('G'))
        .key(KeyCode::Char('l'))
        .key(KeyCode::Char('l'));
    assert_eq!((h.app.grid.row, h.app.grid.col), (2, 2));
    h.key(KeyCode::Enter);
    assert!(h.app.grid.inspecting);
    h.expect_text("note")
        .expect_text("role")
        .expect_text("admin")
        .snap("inspector");

    h.key(KeyCode::Esc);
    assert!(!h.app.grid.inspecting);
    h.key(KeyCode::Char('g')).key(KeyCode::Char('g'));
    assert_eq!(h.app.grid.row, 0);
    h.key(KeyCode::Char('x'));
    assert!(h.app.grid.expanded);
    h.expect_text("日").snap("expanded");
    h.key(KeyCode::Char('x'));
    assert!(!h.app.grid.expanded);
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.grid.row, 2);

    h.key(KeyCode::Char('y'));
    assert_eq!(
        h.clipboard.as_deref(),
        Some("{\"role\":\"admin\",\"active\":true}")
    );
    h.expect_text("cell copied");
    h.key(KeyCode::Char('Y'));
    assert_eq!(
        h.clipboard.as_deref(),
        Some("1,Ada,{\"role\":\"admin\",\"active\":true}")
    );
    h.expect_text("row copied");

    h.key(KeyCode::Char('f'));
    assert!(h.app.grid.frozen);
    h.key(KeyCode::Char('0'));
    assert_eq!(h.app.grid.col, 0);
    h.key(KeyCode::Char('$'));
    assert_eq!(h.app.grid.col, 2);

    h.key(KeyCode::Char(']'));
    assert_eq!(h.app.result_index, 1);
    assert_eq!(h.app.status_message, "result 2/2");
    h.expect_no_text("results 1/2")
        .expect_text("result 1 · 3 rows")
        .expect_text("result 2 · 2 rows")
        .expect_text("Ada")
        .expect_text("ten")
        .expect_text("twenty");
    h.key(KeyCode::Char('['));
    assert_eq!(h.app.result_index, 0);
    assert_eq!(h.app.status_message, "result 1/2");
    h.expect_text("Ada").expect_text("result 1 · 3 rows");
}

#[test]
fn multiple_results_stack_and_scroll_in_one_pane() {
    let mut h = Harness::new(database_app(), 80, 24);
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.results.len(), 2);
    h.expect_text("result 1 · 3 rows").expect_text("Ada");
    assert!(!h.screen().contains("result 2 · 2 rows"));

    // Wheel and PageDown scroll the single results document; row selection
    // stays in the active result block.
    let rects = h.rects();
    h.mouse(
        MouseEventKind::ScrollDown,
        rects.results.x + 3,
        rects.results.y + 3,
    );
    assert_eq!(h.app.grid.combined_scroll, 1);
    h.key(KeyCode::PageDown);
    assert!(h.app.grid.combined_scroll > 0);
    h.expect_text("result 2 · 2 rows");
    h.key(KeyCode::PageUp);
    assert_eq!(h.app.grid.combined_scroll, 0);
    h.expect_text("result 1 · 3 rows").expect_text("Ada");

    // `]` jumps to the next result block and scrolls it into view.
    h.key(KeyCode::Char(']'));
    assert_eq!(h.app.result_index, 1);
    h.expect_text("result 2 · 2 rows").expect_text("twenty");
    h.key(KeyCode::Char('G'));
    h.expect_text("twenty");
    assert_eq!(h.app.grid.row, 1);
    h.key(KeyCode::Char('g')).key(KeyCode::Char('g'));
    h.expect_text("result 2 · 2 rows").expect_text("ten");
    assert_eq!(h.app.grid.row, 0);
}

#[test]
fn dml_result_renders_command_tag_in_data_pane() {
    let mut h = Harness::default_at(80, 24);
    let mut set = ResultSet::new("DELETE 2".into(), Duration::from_millis(2));
    set.command_tag = "DELETE 2".into();
    h.app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(2),
        txn: "idle".into(),
        sql: Some("delete from users where active = false".into()),
    }));
    h.tick();
    h.expect_text("DELETE 2");
    assert_eq!(h.app.status_message, "DELETE 2");
}

#[test]
fn pager_scrolls_searches_wraps_and_closes() {
    let mut app = isolated_app();
    let mut set = ResultSet::new("SELECT 60".into(), Duration::from_secs(1));
    set.columns = vec!["line".into()];
    for index in 0..60 {
        let value = if index == 40 {
            "needle here".to_owned()
        } else {
            format!("row {index:02}")
        };
        set.rows.push(vec![Some(value)]);
    }
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(5),
        txn: "idle".into(),
        sql: Some("select n from generate_series(0, 59) n".into()),
    }));
    let mut h = Harness::new(app, 100, 30);
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('P'));
    assert!(h.app.pager.open);
    h.expect_text("pager 1:").expect_text("row 00");

    h.key(KeyCode::Char('G'));
    assert!(h.app.pager.top > 0);
    h.expect_text("row 59");
    h.key(KeyCode::Char('g'));
    assert_eq!(h.app.pager.top, 0);
    h.expect_text("row 00");

    h.key(KeyCode::Char('/'));
    assert!(h.app.pager.searching);
    h.text("needle").key(KeyCode::Enter);
    assert!(!h.app.pager.searching);
    assert_eq!(h.app.pager.matches, vec![41]);
    h.expect_text("1 matches").expect_text("needle here");
    h.key(KeyCode::Char('n'));
    h.key(KeyCode::Char('N'));
    assert_eq!(h.app.pager.cursor, 41);

    h.key(KeyCode::Char('w'));
    assert!(h.app.pager.wrap);
    h.expect_text("wrap");
    h.key(KeyCode::Char('q'));
    assert!(!h.app.pager.open);
    h.expect_text("row 00").expect_no_text("pager 1:");
}

#[test]
fn history_snippets_and_settings_pages_cycle_by_cycle() {
    let mut app = isolated_app();
    for (sql, duration, success) in [
        ("select 1", 2, true),
        ("select * from users", 8, true),
        ("delete from users where false", 1, false),
    ] {
        app.history.record(HistoryEntry {
            sql: sql.into(),
            connection: "dev".into(),
            at: 1_700_000_000,
            duration_ms: duration,
            success,
            error: None,
            rows: None,
            pinned: false,
        });
    }
    app.snippets = Snippets {
        snippets: HashMap::from([(
            "count".to_owned(),
            Snippet {
                body: "select count(*) from users;".into(),
                description: "row count".into(),
            },
        )]),
    };

    let mut h = Harness::new(app, 100, 30);
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    h.expect_text("delete from users")
        .expect_text("where false");

    h.key(KeyCode::Char('j'));
    assert_eq!(h.app.history_selected, 1);
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.history_selected, 2);
    h.key(KeyCode::Char('g'));
    assert_eq!(h.app.history_selected, 0);

    h.key(KeyCode::Char('/'));
    assert!(h.app.history_filtering);
    h.text("users").key(KeyCode::Enter);
    assert!(!h.app.history_filtering);
    let filtered = h.app.history_filtered();
    assert_eq!(filtered.len(), 2);
    assert!(
        h.app
            .history
            .entries()
            .iter()
            .any(|entry| entry.sql.contains("where false"))
    );
    h.key(KeyCode::Esc);
    // Esc on the filtered history page returns to SQL.
    assert_eq!(h.app.page, Page::Sql);

    h.alt('2').key(KeyCode::Char('g')).key(KeyCode::Enter);
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.focus, Pane::Editor);
    assert!(h.app.editor.buffer.text().contains("delete from users"));

    // Snippet picker filters, accepts and inserts without running.
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('s'));
    assert!(h.app.picker.open);
    h.expect_text("snippets").expect_text("count");
    h.text("cou");
    assert_eq!(h.app.picker.query, "cou");
    h.key(KeyCode::Enter);
    assert!(!h.app.picker.open);
    assert!(
        h.app
            .editor
            .buffer
            .text()
            .contains("select count(*) from users;")
    );

    // Settings page: cycle the theme and adjust layout widths.
    h.alt('4');
    assert_eq!(h.app.page, Page::Settings);
    h.expect_text("settings")
        .expect_text("vscode")
        .expect_text("Sidebar width");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.theme_name, "petrol");
    h.expect_text("petrol");
    h.key(KeyCode::Char('j')).key(KeyCode::Char('j'));
    assert_eq!(h.app.settings_selected, 2);
    h.key(KeyCode::Char('l'));
    assert!(h.app.layout.editor_height > 0.50);
    h.key(KeyCode::Char('k'));
    assert_eq!(h.app.settings_selected, 1);
    h.key(KeyCode::Char('h'));
    assert!(h.app.layout.tree_width < 0.20);

    h.key(KeyCode::Esc);
    assert_eq!(h.app.page, Page::Sql);
    h.expect_text("No results");
}

#[test]
fn tree_focus_filter_insert_select_and_refresh() {
    let mut h = Harness::new(tree_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('h'));
    assert_eq!(h.app.focus, Pane::Tree);
    h.expect_text("public")
        .expect_text("users")
        .expect_text("orders")
        .snap("tree");

    h.key(KeyCode::Char('j'));
    assert_eq!(h.app.tree.selected, "public.users");
    h.key(KeyCode::Char('j'));
    assert_eq!(h.app.tree.selected, "public.orders");
    h.key(KeyCode::Char('k'));
    assert_eq!(h.app.tree.selected, "public.users");

    h.key(KeyCode::Char('s'));
    assert!(
        h.app
            .editor
            .buffer
            .text()
            .contains("SELECT * FROM \"public\".\"users\" LIMIT 100;")
    );
    assert_eq!(h.app.focus, Pane::Tree);
    h.expect_text("users");

    h.key(KeyCode::Char('/'));
    assert!(h.app.tree_filtering);
    h.text("ord").key(KeyCode::Enter);
    assert!(!h.app.tree_filtering);
    assert_eq!(h.app.tree.filter, "ord");
    let visible = h.app.tree.visible();
    assert!(visible.iter().any(|(id, _)| id == "public.orders"));
    assert!(!visible.iter().any(|(id, _)| id == "public.users"));
    h.expect_text("orders");

    // Plain Esc on the tree does not discard an applied filter or selection.
    let selected_before = h.app.tree.selected.clone();
    h.key(KeyCode::Esc);
    assert_eq!(h.app.tree.filter, "ord");
    assert_eq!(h.app.tree.selected, selected_before);

    // Esc while actively filtering cancels the prompt and clears the filter.
    h.key(KeyCode::Char('/'));
    assert!(h.app.tree_filtering);
    h.key(KeyCode::Esc);
    assert!(!h.app.tree_filtering);
    assert_eq!(h.app.tree.filter, "");
    assert!(
        h.app
            .tree
            .visible()
            .iter()
            .any(|(id, _)| id == "public.users")
    );
    h.expect_text("users");

    h.key(KeyCode::Char('r'));
    assert!(h.app.pending_tree_refresh);
}

#[test]
fn editor_paste_unicode_and_empty_operations() {
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char('i'));
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    h.paste("select '日本語 👩‍💻';\nselect 2;");
    assert!(
        h.app
            .editor
            .buffer
            .text()
            .contains("select '日本語 👩‍💻';\nselect 2;")
    );
    assert!(!h.app.completion.open);
    h.expect_text("select '日");
    h.key(KeyCode::Esc);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Normal);

    // Empty buffer with motions/operators must not panic.
    h.app.editor = EditorState::new("");
    h.key(KeyCode::Char('g')).key(KeyCode::Char('g'));
    h.key(KeyCode::Char('d'));
    h.key(KeyCode::Char('x'));
    h.key(KeyCode::Char('d'));
    h.key(KeyCode::Char('i'))
        .key(KeyCode::Enter)
        .key(KeyCode::Backspace);
    h.key(KeyCode::Esc);
    h.tick();
    h.expect_text("NORMAL");
}

#[test]
fn mouse_clicks_focus_panes_open_context_menu_and_scroll() {
    let mut h = Harness::new(database_app(), 100, 30);
    let rects = h.rects();

    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert_eq!(h.app.focus, Pane::Tree);
    h.expect_text("sidebar");

    let rects = h.rects();
    h.left_click(rects.editor.x + 3, rects.editor.y + 3);
    assert_eq!(h.app.focus, Pane::Editor);
    h.expect_text("editor");

    let rects = h.rects();
    let results_x = rects.results.x + 3;
    let results_y = rects.results.y + 3;
    h.left_click(results_x, results_y);
    assert_eq!(h.app.focus, Pane::Results);

    // Right-click opens the context menu; move and accept copy-cell.
    h.mouse(
        MouseEventKind::Down(MouseButton::Right),
        results_x,
        results_y,
    );
    assert!(h.app.context.open);
    h.expect_text("copy cell")
        .expect_text("copy row")
        .expect_text("inspect cell")
        .expect_text("export CSV");
    h.key(KeyCode::Char('j'));
    assert_eq!(h.app.context.selected, 1);
    h.key(KeyCode::Char('k'));
    assert_eq!(h.app.context.selected, 0);
    h.key(KeyCode::Enter);
    assert!(!h.app.context.open);
    h.expect_text("cell copied");
    assert!(h.clipboard.is_some());

    // Wheel scroll over the grid moves rows; wheel over editor scrolls it.
    let row_before = h.app.grid.row;
    h.mouse(MouseEventKind::ScrollDown, results_x, results_y);
    assert!(h.app.grid.row >= row_before);
    let rects = h.rects();
    h.mouse(
        MouseEventKind::ScrollDown,
        rects.editor.x + 3,
        rects.editor.y + 3,
    );
    assert_eq!(h.app.focus, Pane::Results);

    // Page tabs are clickable; locate the Settings tab on the tab bar.
    let rects = h.rects();
    let settings_x = (rects.tabs.x..rects.tabs.x + rects.tabs.width)
        .find(|&x| pgx_ui::pages::page_at(rects.tabs, x, rects.tabs.y) == Some(Page::Settings))
        .expect("settings tab on bar");
    h.left_click(settings_x, rects.tabs.y);
    assert_eq!(h.app.page, Page::Settings);
}

#[test]
fn resize_to_narrow_tiny_and_recover() {
    let mut h = Harness::default_at(100, 30);
    h.resize(60, 20);
    h.expect_text("Query")
        .expect_text("NORMAL")
        .expect_text("No results")
        .snap("narrow");

    h.resize(10, 4);
    let _ = h.screen();
    h.resize(1, 1);
    let _ = h.screen();
    h.resize(80, 24);
    h.expect_text("No results")
        .expect_text("NORMAL")
        .expect_text("select 1;");

    // A modal open while resizing tiny must still close cleanly.
    h.key(KeyCode::Char('?'));
    h.resize(10, 3);
    let _ = h.screen();
    h.resize(80, 24);
    h.key(KeyCode::Esc);
    h.expect_text("No results");
}

#[test]
fn ui_pages_snapshot_at_standard_size() {
    let mut h = Harness::new(database_app(), 80, 24);
    h.ctrl('w').key(KeyCode::Char('j'));
    h.expect_text("Ada").snap("results_80x24");
    h.alt('3')
        .expect_text("connections")
        .snap("connections_80x24");
    h.alt('4').expect_text("settings").snap("settings_80x24");
    h.alt('2').expect_text("history").snap("history_80x24");
}

#[test]
fn overlays_absorb_mouse_and_context_menu_click_activates_items() {
    let mut h = Harness::new(database_app(), 100, 30);
    h.app.snippets = Snippets {
        snippets: HashMap::from([(
            "demo".to_owned(),
            Snippet {
                body: "select 1;".into(),
                description: String::new(),
            },
        )]),
    };

    // Help overlay absorbs clicks over background panes and tabs.
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    let rects = h.rects();
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert_eq!(h.app.focus, Pane::Editor);
    assert_eq!(h.app.page, Page::Sql);
    assert!(h.app.help_open);
    h.key(KeyCode::Esc);
    assert!(!h.app.help_open);

    // Pager overlay absorbs clicks too.
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);
    h.key(KeyCode::Char('P'));
    assert!(h.app.pager.open);
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert_eq!(h.app.focus, Pane::Results);
    assert_eq!(h.app.page, Page::Sql);
    assert!(h.app.pager.open);
    h.key(KeyCode::Char('q'));
    assert!(!h.app.pager.open);

    // Picker overlay absorbs clicks and stays open.
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('s'));
    assert!(h.app.picker.open);
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert_eq!(h.app.focus, Pane::Results);
    assert_eq!(h.app.page, Page::Sql);
    assert!(h.app.picker.open);
    h.key(KeyCode::Esc);
    assert!(!h.app.picker.open);

    // Right-click still selects the cell and opens the context menu.
    let rects = h.rects();
    let click_x = rects.results.x + 4;
    let click_y = rects.results.y + 3;
    let expected_cell = pgx_ui::results::combined_cell_at_point(
        &h.app.results,
        h.app.result_index,
        &h.app.grid,
        rects.results,
        click_x,
        click_y,
    );
    h.mouse(MouseEventKind::Down(MouseButton::Right), click_x, click_y);
    assert!(h.app.context.open);
    if let Some((set, row, col)) = expected_cell {
        assert_eq!(h.app.result_index, set);
        assert_eq!((h.app.grid.row, h.app.grid.col), (row, col));
    }
    let selected_row = h.app.grid.row;
    let expected_row = h.app.results[0].rows[selected_row]
        .iter()
        .map(|value| value.clone().unwrap_or_else(|| "null".into()))
        .collect::<Vec<_>>()
        .join(",");

    // Clicking the second rendered item runs "copy row" and keeps focus.
    let size = h.term.size().expect("size");
    let area = Rect::new(0, 0, size.width, size.height);
    let label_width = h
        .app
        .context
        .items
        .iter()
        .map(|item| item.label.len())
        .max()
        .unwrap_or(0);
    let width = (label_width as u16 + 4).min(area.width);
    let height = (h.app.context.items.len() as u16 + 2).min(area.height);
    let menu_x = h.app.context.x.min(area.width.saturating_sub(width));
    let menu_y = h.app.context.y.min(area.height.saturating_sub(height));
    let focus_before = h.app.focus;
    h.left_click(menu_x + 2, menu_y + 2);
    assert!(!h.app.context.open);
    assert_eq!(h.app.focus, focus_before);
    assert_eq!(h.app.status_message, "row copied");
    assert_eq!(h.clipboard.as_deref(), Some(expected_row.as_str()));

    // Clicking outside closes the menu without changing the background pane.
    h.mouse(MouseEventKind::Down(MouseButton::Right), click_x, click_y);
    assert!(h.app.context.open);
    let row_before = h.app.grid.row;
    let col_before = h.app.grid.col;
    let rects = h.rects();
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert!(!h.app.context.open);
    assert_eq!(h.app.focus, focus_before);
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!((h.app.grid.row, h.app.grid.col), (row_before, col_before));
}

#[test]
fn non_sql_pages_do_not_leak_grid_or_tree_keymaps_or_scroll() {
    let mut h = Harness::new(database_app(), 100, 30);
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    let rects = h.rects();
    h.left_click(rects.main.x + 2, rects.main.y + 2);
    assert_eq!(h.app.focus, Pane::Results);
    let expanded = h.app.grid.expanded;
    let frozen = h.app.grid.frozen;
    let sort = h.app.grid.sort;
    for key in ['x', 's', 'f', 'P'] {
        h.key(KeyCode::Char(key));
        assert_eq!(h.app.page, Page::History);
        assert_eq!(h.app.grid.expanded, expanded);
        assert_eq!(h.app.grid.frozen, frozen);
        assert_eq!(h.app.grid.sort, sort);
        assert!(!h.app.pager.open);
    }
    // `/` filters history instead of opening the hidden grid search.
    h.key(KeyCode::Char('/'));
    assert!(h.app.history_filtering);
    assert!(!h.app.grid_searching);
    h.key(KeyCode::Esc);

    // Connections scroll must not move the hidden grid.
    h.alt('3');
    assert_eq!(h.app.page, Page::Connections);
    let rects = h.rects();
    h.left_click(rects.main.x + 2, rects.main.y + 2);
    let row_before = h.app.grid.row;
    h.mouse(
        MouseEventKind::ScrollDown,
        rects.main.x + 2,
        rects.main.y + 2,
    );
    h.mouse(
        MouseEventKind::ScrollDown,
        rects.tree.x + 2,
        rects.tree.y + 2,
    );
    assert_eq!(h.app.grid.row, row_before);
    assert_eq!(h.app.editor.scroll, 0);
    // Hidden tree `s` must not insert SQL on the Connections page.
    let text_before = h.app.editor.buffer.text();
    h.alt('3');
    let rects = h.rects();
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    h.key(KeyCode::Char('s'));
    assert_eq!(h.app.editor.buffer.text(), text_before);
    // Right-click does not open the grid context menu off the SQL page.
    let rects = h.rects();
    h.mouse(
        MouseEventKind::Down(MouseButton::Right),
        rects.main.x + 2,
        rects.main.y + 2,
    );
    assert!(!h.app.context.open);
}

#[test]
fn captured_text_inputs_ignore_ctrl_alt_and_escape_still_works() {
    // Command input.
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char(':'));
    h.text("ab");
    assert_eq!(h.app.command, "ab");
    h.alt('3');
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.command, "ab");
    h.ctrl('w');
    assert!(!h.app.pane_prefix);
    assert_eq!(h.app.command, "ab");
    h.ctrl('c');
    assert_eq!(h.app.mode, Mode::Normal);
    assert_eq!(h.app.command, "ab");

    // Grid search input.
    let mut h = Harness::new(database_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('j'));
    h.key(KeyCode::Char('/'));
    assert!(h.app.grid_searching);
    h.text("Ad");
    h.alt('1');
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.grid.query, "Ad");
    h.ctrl('w');
    assert!(!h.app.pane_prefix);
    h.ctrl('c');
    assert!(!h.app.grid_searching);
    assert!(h.app.grid.query.is_empty());

    // History filter.
    let mut h = Harness::new(database_app(), 100, 30);
    h.alt('2').key(KeyCode::Char('/'));
    assert!(h.app.history_filtering);
    h.text("sel");
    h.alt('3');
    assert_eq!(h.app.page, Page::History);
    assert_eq!(h.app.history_query, "sel");
    h.ctrl('c');
    assert!(!h.app.history_filtering);
    assert!(h.app.history_query.is_empty());

    // Tree filter.
    let mut h = Harness::new(tree_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('h'));
    h.key(KeyCode::Char('/'));
    assert!(h.app.tree_filtering);
    h.text("ord");
    h.alt('1');
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.tree.filter, "ord");
    h.ctrl('c');
    assert!(!h.app.tree_filtering);
    assert!(h.app.tree.filter.is_empty());

    // Picker query.
    let mut app = isolated_app();
    app.snippets = Snippets {
        snippets: HashMap::from([(
            "demo".to_owned(),
            Snippet {
                body: "select 1;".into(),
                description: String::new(),
            },
        )]),
    };
    let mut h = Harness::new(app, 100, 30);
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('s'));
    assert!(h.app.picker.open);
    h.text("de");
    h.alt('3');
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.picker.query, "de");
    h.ctrl('c');
    assert!(!h.app.picker.open);
    assert!(h.app.picker.query.is_empty());

    // Pager search input.
    let mut h = Harness::new(database_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('P'));
    assert!(h.app.pager.open);
    h.key(KeyCode::Char('/')).text("Ad");
    h.alt('1');
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.pager.query, "Ad");
    h.ctrl('c');
    assert!(!h.app.pager.searching);
    assert!(h.app.pager.query.is_empty());
    h.key(KeyCode::Esc);
    assert!(!h.app.pager.open);

    // Help modal.
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    h.alt('3');
    assert_eq!(h.app.page, Page::Sql);
    h.ctrl('w');
    assert!(!h.app.pane_prefix);
    h.key(KeyCode::Esc);
    assert!(!h.app.help_open);

    // Connections form typing.
    let mut h = Harness::default_at(100, 30);
    h.alt('3').key(KeyCode::Char('n')).key(KeyCode::Char('i'));
    h.text("http://not-postgres");
    h.alt('1');
    assert_eq!(h.app.page, Page::Connections);
    assert_eq!(
        h.app.conn_form.as_ref().map(|form| form.values[0].as_str()),
        Some("http://not-postgres")
    );
    h.ctrl('c');
    assert_eq!(
        h.app.conn_form.as_ref().map(|form| form.values[0].as_str()),
        Some("http://not-postgres")
    );
    assert!(!h.app.conn_form.as_ref().expect("form").typing);
}

#[test]
fn editor_searching_handles_keys_before_focus_and_page_shortcuts() {
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char('/'));
    assert!(h.app.editor_searching);
    h.alt('2');
    assert_eq!(h.app.page, Page::Sql);
    assert!(h.app.editor_searching);
    h.ctrl('w');
    assert!(!h.app.pane_prefix);
    assert!(h.app.editor_searching);
    h.text("sel");
    assert_eq!(h.app.editor_search, "sel");
    h.ctrl('c');
    assert!(!h.app.editor_searching);
    assert!(h.app.editor_search.is_empty());
}

fn fixture_graph() -> pgx_db::schema_graph::SchemaGraph {
    use pgx_db::schema_graph::{GraphColumn, GraphEdge, GraphTable, SchemaGraph};
    SchemaGraph {
        tables: vec![
            GraphTable {
                schema: "public".into(),
                name: "users".into(),
                columns: vec![
                    GraphColumn {
                        name: "id".into(),
                        data_type: "integer".into(),
                        pk: true,
                        nullable: false,
                        default: Some("nextval('users_id_seq')".into()),
                    },
                    GraphColumn {
                        name: "name".into(),
                        data_type: "text".into(),
                        pk: false,
                        nullable: false,
                        default: None,
                    },
                ],
            },
            GraphTable {
                schema: "public".into(),
                name: "orders".into(),
                columns: vec![
                    GraphColumn {
                        name: "id".into(),
                        data_type: "integer".into(),
                        pk: true,
                        nullable: false,
                        default: None,
                    },
                    GraphColumn {
                        name: "user_id".into(),
                        data_type: "integer".into(),
                        pk: false,
                        nullable: false,
                        default: None,
                    },
                ],
            },
        ],
        edges: vec![GraphEdge {
            from_schema: "public".into(),
            from_table: "orders".into(),
            from_column: "user_id".into(),
            to_schema: "public".into(),
            to_table: "users".into(),
            to_column: "id".into(),
        }],
    }
}

#[test]
fn maximize_palette_help_search_and_schema_context_work() {
    use crate::action::PickerMode;
    let mut h = Harness::new(database_app(), 100, 30);
    // Maximize/restore via Ctrl-w z and Space z.
    h.ctrl('w').key(KeyCode::Char('z'));
    assert_eq!(h.app.layout.maximized, Some(Pane::Editor));
    h.expect_text("maximized editor");
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('z'));
    assert_eq!(h.app.layout.maximized, None);
    // Switching pages clears maximize.
    h.ctrl('w').key(KeyCode::Char('z'));
    assert_eq!(h.app.layout.maximized, Some(Pane::Editor));
    h.alt('2');
    assert_eq!(h.app.layout.maximized, None);

    // Ctrl-p command palette fuzzy-filters and executes actions.
    h.alt('1');
    h.key_mod(KeyCode::Char('p'), KeyModifiers::CONTROL);
    assert!(h.app.picker.open);
    assert_eq!(h.app.picker_mode, PickerMode::Commands);
    h.text("settings");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.page, Page::Settings);
    assert!(!h.app.picker.open);

    // Help overlay search filters rows.
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    h.key(KeyCode::Char('/'));
    assert!(h.app.help_searching);
    h.text("pane");
    h.key(KeyCode::Enter);
    assert!(!h.app.help_searching);
    h.expect_text("focus pane")
        .expect_text("maximize / restore pane");
    h.key(KeyCode::Char('/')).key(KeyCode::Esc);
    assert!(h.app.help_filter.is_empty());
    h.key(KeyCode::Esc);
    assert!(!h.app.help_open);

    // Schema card context menu: query/copy actions act on the clicked table.
    let mut app = tree_app();
    app.schema_graph = fixture_graph();
    let mut h = Harness::new(app, 100, 30);
    h.key_mod(KeyCode::Char('5'), KeyModifiers::ALT);
    h.app.reduce(Action::SchemaContextOpen {
        x: 5,
        y: 5,
        table: 1,
    });
    assert!(h.app.context.open);
    assert_eq!(h.app.schema_map.selected, 1);
    h.key(KeyCode::Char('j'));
    h.key(KeyCode::Enter);
    assert_eq!(h.clipboard.as_deref(), Some("public.orders"));

    h.app.reduce(Action::SchemaContextOpen {
        x: 5,
        y: 5,
        table: 1,
    });
    h.key(KeyCode::Enter);
    assert_eq!(h.app.page, Page::Sql);
    assert!(
        h.app
            .editor
            .buffer
            .text()
            .contains("SELECT * FROM \"public\".\"orders\" LIMIT 100;")
    );
}

#[test]
fn connecting_to_new_db_clears_connection_scoped_state() {
    let mut app = tree_app();
    app.schema_graph = fixture_graph();
    app.grid.row = 1;
    app.grid.col = 2;
    app.grid.top = 1;
    app.grid.inspecting = true;
    app.grid.detail_mode = true;
    app.last_sql = Some("select old".into());
    app.result_sql = Some("select old".into());
    app.output_file = Some("/tmp/old.out".into());
    app.history_scope_all = true;
    app.history_query = "old".into();
    app.history_selected = 2;
    app.pending_graph_refresh = true;
    let old_buffer = app.editor.buffer.text();
    let old_label = app.connection_label.clone();
    let old_identity = app.connection_identity.clone();

    app.reduce(Action::DbEvent(DbEvent::Connected {
        label: "postgres://other:***@db.internal:5432/other".into(),
        identity: "other@db.internal:5432/other?sslmode=prefer".into(),
    }));
    assert!(app.connected);
    assert_ne!(app.connection_label, old_label);
    assert_ne!(app.connection_identity, old_identity);
    assert_eq!(app.txn, "idle");
    assert!(app.results.is_empty());
    assert_eq!(app.result_index, 0);
    assert_eq!(app.grid.row, 0);
    assert_eq!(app.grid.col, 0);
    assert_eq!(app.grid.top, 0);
    assert!(app.grid.widths.is_empty());
    assert!(!app.grid.inspecting);
    assert!(!app.grid.detail_mode);
    assert!(app.last_sql.is_none());
    assert!(app.result_sql.is_none());
    assert!(app.output_file.is_none());
    assert!(app.tree_nodes.is_empty());
    assert!(app.tree_loaded.is_empty());
    assert!(app.schema_graph.tables.is_empty());
    assert!(app.pending_tree_refresh);
    assert!(!app.pending_graph_refresh);
    assert!(!app.history_scope_all);
    assert!(app.history_query.is_empty());
    assert_eq!(app.history_selected, 0);
    // Editor buffer survives a connection switch.
    assert_eq!(app.editor.buffer.text(), old_buffer);

    // Reconnecting to the same target keeps the displayed result sets.
    let mut same = database_app();
    let label = same.connection_label.clone();
    let identity = same.connection_identity.clone();
    let sets_before = same.results.len();
    same.grid.inspecting = true;
    same.reduce(Action::DbEvent(DbEvent::Connected { label, identity }));
    assert_eq!(same.results.len(), sets_before);
    assert!(!same.grid.inspecting);
    assert!(same.pending_tree_refresh);
}

#[test]
fn history_page_is_scoped_to_current_connection_and_can_show_all() {
    let mut app = isolated_app();
    app.connected = true;
    app.connection_label = "postgres://dev@localhost:5432/dev".into();
    app.connection_identity = "dev@localhost:5432/dev?sslmode=prefer".into();
    for (sql, connection) in [
        ("select 'from_dev'", "dev@localhost:5432/dev?sslmode=prefer"),
        ("select 'from_prod'", "prod@db:5432/app?sslmode=prefer"),
    ] {
        app.history.record(HistoryEntry {
            sql: sql.into(),
            connection: connection.into(),
            at: 1_700_000_000,
            duration_ms: 1,
            success: true,
            error: None,
            rows: None,
            pinned: false,
        });
    }
    let mut h = Harness::new(app, 100, 30);
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    assert_eq!(h.app.history_filtered().len(), 1);
    h.expect_text("from_dev").expect_no_text("from_prod");
    h.expect_text("history · current");

    h.key(KeyCode::Char('a'));
    assert!(h.app.history_scope_all);
    assert_eq!(h.app.history_filtered().len(), 2);
    h.expect_text("from_prod").expect_text("history · all");

    h.key(KeyCode::Char('a'));
    assert!(!h.app.history_scope_all);
    assert_eq!(h.app.history_filtered().len(), 1);
    h.expect_no_text("from_prod");
}

#[test]
fn results_row_numbers_filter_copy_formats_and_autofit() {
    let mut h = Harness::new(database_app(), 120, 35);
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);

    h.key(KeyCode::Char('r'));
    assert!(h.app.grid.show_rownums);
    h.expect_text(" 1 │").expect_text(" # │");

    h.key(KeyCode::Char('/'))
        .text("Ada")
        .key(KeyCode::Enter)
        .key(KeyCode::Char('F'));
    assert!(h.app.grid.filter_only);
    h.expect_text("Ada").expect_no_text("Grace");
    h.key(KeyCode::Char('F'));
    assert!(!h.app.grid.filter_only);
    h.expect_text("Grace");

    h.key_mod(KeyCode::Char('p'), KeyModifiers::CONTROL);
    h.text("copy as JSON");
    h.key(KeyCode::Enter);
    let copied = h.clipboard.clone().unwrap_or_default();
    assert!(copied.trim_start().starts_with('['), "{copied}");

    h.app.reduce(Action::GridAutoFitColumn(1));
    let width = h.app.grid.widths[1];
    assert!((6..=80).contains(&width));
    assert_ne!(width, 14);
}

#[test]
fn history_pins_errors_rows_and_snippet_manager_commands() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-roadmap-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let history_path = dir.join("history.jsonl");
    let snippets_path = dir.join("snippets.toml");
    let mut app = isolated_app();
    app.connected = true;
    app.connection_label = "dev".into();
    app.connection_identity = "dev".into();
    app.history_path = Some(history_path.clone());
    app.snippets_path = Some(snippets_path.clone());
    app.history.record(HistoryEntry {
        sql: "select broken".into(),
        connection: "dev".into(),
        at: 1_700_000_001,
        duration_ms: 4,
        success: false,
        error: Some("relation does not exist".into()),
        rows: Some(3),
        pinned: false,
    });
    let mut h = Harness::new(app, 110, 30);
    h.alt('2');
    h.expect_text("relation does not exist")
        .expect_text("3 rows");
    h.key(KeyCode::Char('p'));
    assert!(h.app.history.entries()[0].pinned);
    h.expect_text("★");
    h.expect_text("pinned");
    let saved = pgx_db::history::History::load(&history_path);
    assert!(saved.entries()[0].pinned);
    h.key(KeyCode::Char('p'));
    assert!(!h.app.history.entries()[0].pinned);

    h.alt('1');
    h.key(KeyCode::Char(':'))
        .text("snippet add count select count(*) from users")
        .key(KeyCode::Enter);
    assert_eq!(
        h.app.snippets.get("count").map(|s| s.body.as_str()),
        Some("select count(*) from users")
    );
    assert!(snippets_path.exists());
    h.key(KeyCode::Char(':'))
        .text("snippet del count")
        .key(KeyCode::Enter);
    assert!(h.app.snippets.get("count").is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn schema_graph_focus_modes_layout_labels_and_open_in_tree() {
    let mut app = tree_app();
    app.schema_graph = fixture_graph();
    let mut h = Harness::new(app, 100, 30);
    h.alt('5');
    h.key(KeyCode::Char('c'));
    assert_eq!(h.app.schema_map.focus_mode, 1);
    assert_eq!(h.app.schema_map.focus_mode_label(), "connected");
    h.key(KeyCode::Char('c'));
    assert_eq!(h.app.schema_map.focus_mode, 2);
    h.key(KeyCode::Char('c'));
    assert_eq!(h.app.schema_map.focus_mode, 0);
    h.key(KeyCode::Char('e'));
    assert!(h.app.schema_map.show_edge_labels);
    h.key(KeyCode::Char('v'));
    assert!(h.app.schema_map.compact_layout);
    h.key(KeyCode::Char('t'));
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.focus, Pane::Tree);
    assert_eq!(h.app.tree.selected, "public.users");
}

#[test]
fn casual_editor_types_and_navigates_without_helix_modes() {
    let mut app = isolated_app();
    app.casual_editing = true;
    app.editor = EditorState::new("");
    app.editor.set_mode(pgx_edit::mode::Mode::Normal);
    let mut h = Harness::new(app, 100, 30);
    // Idle casual mode: Enter starts editing.
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Normal);
    h.key(KeyCode::Enter);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    for ch in "select 1;".chars() {
        h.key(KeyCode::Char(ch));
    }
    assert_eq!(h.app.editor.buffer.text(), "select 1;");
    h.key(KeyCode::Home);
    assert_eq!(h.app.editor.selection.head(), 0);
    for ch in "-- ".chars() {
        h.key(KeyCode::Char(ch));
    }
    assert_eq!(h.app.editor.buffer.text(), "-- select 1;");
    h.key(KeyCode::End);
    assert_eq!(h.app.editor.selection.head(), 12);
    h.key(KeyCode::Enter);
    assert_eq!(h.app.editor.buffer.text(), "-- select 1;\n");
    for ch in "select 2;".chars() {
        h.key(KeyCode::Char(ch));
    }
    assert_eq!(h.app.editor.buffer.text(), "-- select 1;\nselect 2;");
    h.key(KeyCode::Left);
    h.key(KeyCode::Delete);
    assert_eq!(h.app.editor.buffer.text(), "-- select 1;\nselect 2");
    h.key(KeyCode::Esc);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Normal);
    h.expect_text("CASUAL");
    // Idle Space opens the menu, and `i` is the other edit hotkey.
    h.key(KeyCode::Char(' '));
    assert!(h.app.space_prefix);
    h.key(KeyCode::Char(' '));
    assert!(!h.app.space_prefix);
    h.key(KeyCode::Char('i'));
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    h.expect_text("EDIT");
}

#[test]
fn ctrl_space_menu_switches_tabs_while_casual_editing() {
    let mut app = isolated_app();
    app.casual_editing = true;
    app.editor.set_mode(pgx_edit::mode::Mode::Normal);
    let mut h = Harness::new(app, 100, 30);
    // Idle casual mode leaves plain Space for the menu.
    h.key(KeyCode::Char(' '));
    assert!(h.app.space_prefix);
    h.key(KeyCode::Char(' '));
    assert!(!h.app.space_prefix);
    h.key(KeyCode::Enter);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    // Plain Space types a space while editing.
    h.key(KeyCode::Char(' '));
    assert!(!h.app.space_prefix);
    assert!(
        h.app.editor.buffer.text().contains(" -- pgx") || h.app.editor.buffer.text().ends_with(' ')
    );

    // Ctrl-Space opens the menu while editing; n creates a second tab, 1/2 switch.
    h.key_mod(KeyCode::Char(' '), KeyModifiers::CONTROL);
    assert!(h.app.space_prefix);
    h.key(KeyCode::Char('n'));
    assert_eq!(h.app.tabs.len(), 2);
    assert_eq!(h.app.tabs.active, 1);
    h.key_mod(KeyCode::Char(' '), KeyModifiers::CONTROL)
        .key(KeyCode::Char('1'));
    assert_eq!(h.app.tabs.active, 0);
    h.key_mod(KeyCode::Char(' '), KeyModifiers::CONTROL)
        .key(KeyCode::Char('2'));
    assert_eq!(h.app.tabs.active, 1);

    // Palette can also switch tabs.
    h.key_mod(KeyCode::Char('p'), KeyModifiers::CONTROL);
    h.text("tab: 1");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.tabs.active, 0);
}

#[test]
fn casual_editor_autocompletes_table_names() {
    use pgx_db::catalog::{NodeKind, make_node};
    let mut app = isolated_app();
    app.casual_editing = true;
    app.editor = EditorState::new("select * from ");
    app.editor.set_mode(pgx_edit::mode::Mode::Insert);
    app.focus = Pane::Editor;
    app.reduce(Action::DbEvent(DbEvent::CatalogLoaded(vec![
        make_node(
            "public.users".into(),
            Some("public".into()),
            NodeKind::Table,
            "users".into(),
            true,
        ),
        make_node(
            "public.orders".into(),
            Some("public".into()),
            NodeKind::Table,
            "orders".into(),
            true,
        ),
    ])));
    let mut h = Harness::new(app, 100, 30);
    h.key(KeyCode::Char('u'));
    assert!(h.app.completion.open, "typing should open completion");
    assert!(
        h.app
            .completion
            .candidates
            .iter()
            .any(|candidate| candidate.label == "users")
    );
    h.expect_text("users");
    h.key(KeyCode::Tab);
    assert_eq!(h.app.editor.buffer.text(), "select * from users");
    assert!(!h.app.completion.open);
}

#[test]
fn horizontal_scroll_keys_mouse_and_inspector_overlay() {
    // Editor: Shift+Right scrolls long lines; scrollbar appears on the border.
    let mut app = isolated_app();
    app.editor = EditorState::new(&"select ".repeat(40));
    let mut h = Harness::new(app, 80, 24);
    h.key_mod(KeyCode::Right, KeyModifiers::SHIFT);
    assert!(h.app.editor.left_col > 0);
    h.expect_text("editor · col");
    h.expect_text("◀");

    // Tree: Right/Left and horizontal wheel scroll long labels.
    let mut app = isolated_app();
    app.tree.set_roots(vec![pgx_ui::tree::TreeNode {
        id: "public.a_very_long_table_name".into(),
        label: "a_very_long_table_name".into(),
        leaf: true,
        expanded: false,
        children: Vec::new(),
    }]);
    app.focus = Pane::Tree;
    let mut h = Harness::new(app, 80, 24);
    h.key(KeyCode::Right);
    assert_eq!(h.app.tree.left, 4);
    h.expect_text("schema · col 5");
    h.expect_text("◀");
    let rects = h.rects();
    h.mouse(
        MouseEventKind::ScrollLeft,
        rects.tree.x + 2,
        rects.tree.y + 2,
    );
    assert_eq!(h.app.tree.left, 0);

    // Results: arrows / horizontal wheel scroll columns; bar and title update.
    let mut h = Harness::new(database_app(), 80, 24);
    h.app.grid.widths = vec![20, 20, 20];
    h.ctrl('w').key(KeyCode::Char('j'));
    h.key(KeyCode::Right);
    assert_eq!(h.app.grid.col, 1);
    h.expect_text("cols ");
    h.expect_text("◀");
    let rects = h.rects();
    h.mouse(
        MouseEventKind::ScrollLeft,
        rects.results.x + 3,
        rects.results.y + 3,
    );
    assert_eq!(h.app.grid.col, 0);

    // Inspector is a clean overlay now, not a mangled column box.
    h.key(KeyCode::Enter);
    assert!(h.app.grid.inspecting);
    h.expect_text("inspect · id");
    h.key(KeyCode::Esc);
    assert!(!h.app.grid.inspecting);
}

#[test]
fn reconnect_banner_shows_retry_countdown_and_last_connected_time() {
    let mut h = Harness::new(database_app(), 110, 30);
    assert!(h.app.last_connected_at.is_some());
    h.app.reduce(Action::DbEvent(DbEvent::Disconnected));
    h.tick();
    h.expect_text("retry in 5s")
        .expect_text("last connected")
        .expect_text("Enter now");
    h.app.reduce(Action::ReconnectTick);
    h.tick();
    h.expect_text("retry in 4s");
    h.app.reduce(Action::ReconnectTick);
    h.app.reduce(Action::ReconnectTick);
    h.app.reduce(Action::ReconnectTick);
    h.app.reduce(Action::ReconnectTick);
    h.tick();
    assert!(!h.app.connection_lost);
    assert!(h.app.pending_reconnect);
}

#[test]
fn query_errors_render_in_copyable_error_column() {
    let mut h = Harness::new(database_app(), 120, 35);
    h.app.reduce(Action::DbEvent(DbEvent::Error {
        message: "syntax error at or near \"FROM\"".into(),
        position: Some(8),
        buffer_start: 0,
        txn: "Failed".into(),
    }));
    assert_eq!(h.app.results.len(), 1);
    assert_eq!(h.app.results[0].columns, vec!["kind", "error"]);
    assert_eq!(h.app.grid.col, 1);
    h.ctrl('w').key(KeyCode::Char('j'));
    h.expect_text("syntax error at or near");
    h.key(KeyCode::Char('y'));
    assert_eq!(
        h.clipboard.as_deref(),
        Some("syntax error at or near \"FROM\"")
    );
}

#[test]
fn command_palette_recents_dynamic_entries_and_notifications_inbox() {
    let mut h = Harness::default_at(110, 30);
    h.key_mod(KeyCode::Char('p'), KeyModifiers::CONTROL);
    assert!(h.app.picker.open);
    assert!(
        h.app
            .picker
            .items
            .iter()
            .any(|item| item.value == "theme:nord")
    );
    assert!(
        h.app
            .picker
            .items
            .iter()
            .any(|item| item.value == "setting:0")
    );
    h.text("theme: nord");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.theme_name, "nord");
    h.key_mod(KeyCode::Char('p'), KeyModifiers::CONTROL);
    assert_eq!(h.app.picker.items[0].value, "theme:nord");
    h.key(KeyCode::Esc);

    let mut h = Harness::new(database_app(), 120, 35);
    h.app.reduce(Action::DbEvent(DbEvent::Notify {
        channel: "jobs".into(),
        payload: "done".into(),
    }));
    h.ctrl('w').key(KeyCode::Char('j'));
    h.app
        .reduce(Action::PanelSwitch(pgx_ui::pages::PanelTab::Output));
    h.tick();
    h.expect_text("jobs")
        .expect_text("done")
        .expect_text("recent toasts");
    h.key(KeyCode::Char('/')).text("zzz").key(KeyCode::Enter);
    h.expect_text("no matching notifications");
    h.key(KeyCode::Char('c'));
    assert!(h.app.notifications.is_empty());
    h.expect_text("no notifications yet");
}

#[test]
fn schema_map_opens_navigates_and_inserts_selected_query() {
    let mut app = tree_app();
    app.schema_graph = fixture_graph();
    let mut h = Harness::new(app, 100, 30);

    h.key(KeyCode::Char(' ')).key(KeyCode::Char('d'));
    assert_eq!(h.app.page, Page::Schema);
    h.expect_text("schema graph")
        .expect_text("users")
        .expect_text("orders")
        .expect_text("PK")
        .expect_text("FK")
        .expect_text("user_id");

    assert_eq!(h.app.schema_map.zoom, 0);
    h.key(KeyCode::Char('-'));
    assert_eq!(h.app.schema_map.zoom, -1);
    h.key(KeyCode::Char('+'));
    assert_eq!(h.app.schema_map.zoom, 0);
    for _ in 0..4 {
        h.key(KeyCode::Char('+'));
    }
    assert_eq!(h.app.schema_map.zoom, 4);
    for _ in 0..4 {
        h.key(KeyCode::Char('-'));
    }
    assert_eq!(h.app.schema_map.zoom, 0);
    h.key(KeyCode::Char('0'));
    assert_eq!(h.app.schema_map.offset_x, 0);
    assert_eq!(h.app.schema_map.offset_y, 0);

    h.key(KeyCode::Tab);
    assert_eq!(h.app.schema_map.selected, 1);
    assert!(
        h.screen().contains('▶') || h.screen().contains('◀'),
        "expected straight relation arrows on the schema graph"
    );

    h.key(KeyCode::Char('/'));
    assert!(h.app.schema_map.filtering);
    h.text("order");
    h.key(KeyCode::Enter);
    assert!(!h.app.schema_map.filtering);
    assert_eq!(h.app.schema_map.filter, "order");
    assert_eq!(h.app.schema_map.selected, 1);
    h.key(KeyCode::Enter);
    assert_eq!(h.app.page, Page::Sql);
    assert_eq!(h.app.focus, Pane::Editor);
    assert!(
        h.app
            .editor
            .buffer
            .text()
            .contains("SELECT * FROM \"public\".\"orders\" LIMIT 100;")
    );

    h.key(KeyCode::Char(':')).text("schema").key(KeyCode::Enter);
    assert_eq!(h.app.page, Page::Schema);
    h.key(KeyCode::Esc);
    assert_eq!(h.app.page, Page::Sql);
}

#[test]
fn schema_map_open_without_graph_requests_background_load() {
    let mut app = tree_app();
    app.schema_graph = Default::default();
    app.reduce(Action::SchemaMapOpen);
    assert_eq!(app.page, Page::Schema);
    assert!(app.pending_graph_refresh);
    app.reduce(Action::DbEvent(DbEvent::SchemaGraph(Box::new(
        fixture_graph(),
    ))));
    assert!(!app.pending_graph_refresh);
    assert_eq!(app.schema_graph.tables.len(), 2);
}

#[test]
fn schema_page_is_reachable_from_header_tab_and_alt_5() {
    let mut app = tree_app();
    app.schema_graph = fixture_graph();
    let mut h = Harness::new(app, 100, 30);

    h.key_mod(KeyCode::Char('5'), KeyModifiers::ALT);
    assert_eq!(h.app.page, Page::Schema);
    h.expect_text("schema graph").expect_text("orders");
    h.key(KeyCode::Esc);
    assert_eq!(h.app.page, Page::Sql);

    let rects = h.rects();
    let schema_x = (rects.tabs.x..rects.tabs.x + rects.tabs.width)
        .find(|&x| pgx_ui::pages::page_at(rects.tabs, x, rects.tabs.y) == Some(Page::Schema))
        .expect("schema tab");
    h.left_click(schema_x, rects.tabs.y);
    assert_eq!(h.app.page, Page::Schema);
}

#[test]
fn page_switch_clears_hidden_grid_and_tree_filter_inputs() {
    let mut h = Harness::new(database_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('/'));
    assert!(h.app.grid_searching);
    let rects = h.rects();
    let history_x = (rects.tabs.x..rects.tabs.x + rects.tabs.width)
        .find(|&x| pgx_ui::pages::page_at(rects.tabs, x, rects.tabs.y) == Some(Page::History))
        .expect("history tab");
    h.left_click(history_x, rects.tabs.y);
    assert_eq!(h.app.page, Page::History);
    assert!(!h.app.grid_searching);

    h.alt('1').ctrl('w').key(KeyCode::Char('h'));
    h.key(KeyCode::Char('/'));
    assert!(h.app.tree_filtering);
    let rects = h.rects();
    let connections_x = (rects.tabs.x..rects.tabs.x + rects.tabs.width)
        .find(|&x| pgx_ui::pages::page_at(rects.tabs, x, rects.tabs.y) == Some(Page::Connections))
        .expect("connections tab");
    h.left_click(connections_x, rects.tabs.y);
    assert_eq!(h.app.page, Page::Connections);
    assert!(!h.app.tree_filtering);
}

#[test]
fn table_detail_renders_wrapped_inside_results_pane() {
    let mut h = Harness::new(tree_app(), 100, 30);
    h.ctrl('w')
        .key(KeyCode::Char('h'))
        .key(KeyCode::Char('j'))
        .key(KeyCode::Enter);
    assert_eq!(h.app.pending_tree_detail.as_deref(), Some("public.users"));
    let detail = "Table \"public.users\"\nColumns:\n id integer\n name text\nIndexes:\n    CREATE UNIQUE INDEX users_pkey ON public.users USING btree (id)";
    h.app.reduce(Action::DbEvent(DbEvent::CatalogDetail {
        id: "public.users".into(),
        text: detail.into(),
    }));
    h.tick();
    assert!(!h.app.pager.open);
    assert!(h.app.grid.detail_mode);
    h.expect_text("Table \"public.users\"")
        .expect_text("name text")
        .expect_no_text("pager 1:");

    // Focus results: j scrolls the detail inside the same pane.
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('j'));
    assert_eq!(h.app.grid.row, 1);
    assert_eq!(h.app.grid.top, 1);
    assert_eq!(h.app.focus, Pane::Results);
    // Detail results have one column; horizontal navigation must clamp.
    h.key(KeyCode::Char('l'));
    assert_eq!(h.app.grid.col, 0);
    h.expect_no_text("pager 1:");
}

#[test]
fn table_detail_scrolls_with_many_lines() {
    let mut h = Harness::new(tree_app(), 100, 30);
    let detail: String = (0..50)
        .map(|i| format!("detail line {i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    h.app.reduce(Action::DbEvent(DbEvent::CatalogDetail {
        id: "public.users".into(),
        text: detail,
    }));
    h.tick();
    h.expect_text("detail line 00");
    h.ctrl('w').key(KeyCode::Char('j'));
    for _ in 0..20 {
        h.key(KeyCode::Char('j'));
    }
    assert_eq!(h.app.grid.top, 20);
    h.expect_text("detail line 20");

    // Loading a normal query result leaves detail mode.
    h.app.reduce(Action::DbEvent(DbEvent::Results {
        sets: fixture_sets(),
        elapsed: Duration::from_millis(5),
        txn: "idle".into(),
        sql: Some("select 1".into()),
    }));
    h.tick();
    assert!(!h.app.grid.detail_mode);
}

#[test]
fn pager_search_escape_cancels_and_preserves_previous_matches() {
    let mut app = isolated_app();
    let mut set = ResultSet::new("SELECT 60".into(), Duration::from_secs(1));
    set.columns = vec!["line".into()];
    for index in 0..60 {
        let value = if index == 41 {
            "needle here".to_owned()
        } else {
            format!("row {index:02}")
        };
        set.rows.push(vec![Some(value)]);
    }
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(5),
        txn: "idle".into(),
        sql: Some("select n".into()),
    }));
    let mut h = Harness::new(app, 100, 30);
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('P'));
    assert!(h.app.pager.open);
    h.key(KeyCode::Char('/')).text("needle").key(KeyCode::Enter);
    assert_eq!(h.app.pager.matches, vec![42]);
    assert_eq!(h.app.pager.cursor, 42);
    assert_eq!(h.app.pager.status, "1 matches");

    h.key(KeyCode::Char('/'));
    assert!(h.app.pager.searching);
    h.text("row");
    h.key(KeyCode::Esc);
    assert!(!h.app.pager.searching);
    assert!(h.app.pager.query.is_empty());
    assert_eq!(h.app.pager.matches, vec![42]);
    assert_eq!(h.app.pager.cursor, 42);
    assert_eq!(h.app.pager.status, "1 matches");
    h.expect_text("needle here");
}

#[test]
fn hidden_editor_insert_mode_does_not_block_global_keys_on_other_pages_or_panes() {
    // Results focus with the editor hidden in Insert mode.
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char('i'));
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);
    h.key(KeyCode::Char(' '));
    assert!(h.app.space_prefix);
    h.key(KeyCode::Esc);
    assert!(!h.app.space_prefix);
    h.key(KeyCode::Char(':'));
    assert_eq!(h.app.mode, Mode::Command);
    h.key(KeyCode::Esc);
    assert_eq!(h.app.mode, Mode::Normal);
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    h.key(KeyCode::Esc);
    assert!(!h.app.help_open);
    h.key(KeyCode::Char('q'));
    assert!(h.app.quit);

    // Non-SQL page with the editor hidden in Insert mode.
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char('i'));
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Insert);
    h.key(KeyCode::Char(' '));
    assert!(h.app.space_prefix);
    h.key(KeyCode::Esc);
    assert!(!h.app.space_prefix);
    h.key(KeyCode::Char(':'));
    assert_eq!(h.app.mode, Mode::Command);
    h.key(KeyCode::Esc);
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    h.key(KeyCode::Esc);
    h.key(KeyCode::Char('q'));
    assert!(h.app.quit);
}

#[test]
fn paste_routes_to_the_active_text_target_only() {
    // Command input appends text; editor buffer is untouched.
    let mut h = Harness::default_at(100, 30);
    let editor_before = h.app.editor.buffer.text();
    h.key(KeyCode::Char(':'));
    h.paste("theme petrol");
    assert_eq!(h.app.command, "theme petrol");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
    h.key(KeyCode::Esc);

    // Editor paste works when the editor is the active target.
    h.key(KeyCode::Char('i'));
    h.paste("select 9;");
    assert!(h.app.editor.buffer.text().contains("select 9;"));
    h.key(KeyCode::Esc);
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);

    // No safe target on Results focus: paste is ignored.
    let editor_before = h.app.editor.buffer.text();
    h.paste("leak");
    assert_eq!(h.app.editor.buffer.text(), editor_before);

    // Grid search.
    h.key(KeyCode::Char('/'));
    assert!(h.app.grid_searching);
    h.paste("Ada\n");
    assert_eq!(h.app.grid.query, "Ada");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
    h.key(KeyCode::Esc);

    // Tree filter.
    let mut h = Harness::new(tree_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('h'));
    h.key(KeyCode::Char('/'));
    assert!(h.app.tree_filtering);
    let editor_before = h.app.editor.buffer.text();
    h.paste("ord");
    assert_eq!(h.app.tree.filter, "ord");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
    h.key(KeyCode::Esc);

    // History filter.
    let mut app = isolated_app();
    app.history.record(HistoryEntry {
        sql: "select 1".into(),
        connection: "dev".into(),
        at: 1_700_000_000,
        duration_ms: 1,
        success: true,
        error: None,
        rows: None,
        pinned: false,
    });
    let mut h = Harness::new(app, 100, 30);
    h.alt('2').key(KeyCode::Char('/'));
    assert!(h.app.history_filtering);
    let editor_before = h.app.editor.buffer.text();
    h.paste("select");
    assert_eq!(h.app.history_query, "select");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
    h.key(KeyCode::Esc);

    // Picker query.
    let mut app = isolated_app();
    app.snippets = Snippets {
        snippets: HashMap::from([(
            "demo".to_owned(),
            Snippet {
                body: "select 1;".into(),
                description: String::new(),
            },
        )]),
    };
    let mut h = Harness::new(app, 100, 30);
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('s'));
    assert!(h.app.picker.open);
    let editor_before = h.app.editor.buffer.text();
    h.paste("de");
    assert_eq!(h.app.picker.query, "de");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
    h.key(KeyCode::Esc);

    // Pager search query.
    let mut h = Harness::new(database_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('P'));
    h.key(KeyCode::Char('/'));
    assert!(h.app.pager.searching);
    let editor_before = h.app.editor.buffer.text();
    h.paste("Ada");
    assert_eq!(h.app.pager.query, "Ada");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
    h.key(KeyCode::Esc);
    assert!(!h.app.pager.searching);
    h.key(KeyCode::Char('q'));

    // Non-SQL page with no text target ignores paste.
    let mut h = Harness::default_at(100, 30);
    let editor_before = h.app.editor.buffer.text();
    h.alt('2');
    h.paste("leak");
    assert_eq!(h.app.editor.buffer.text(), editor_before);
}

#[test]
fn focus_page_switch_and_mouse_down_clear_transient_input_state() {
    let mut h = Harness::new(tree_app(), 100, 30);

    // Focus from a mouse-down clears editor search and key prefixes.
    h.key(KeyCode::Char('/'));
    assert!(h.app.editor_searching);
    let rects = h.rects();
    h.left_click(rects.tree.x + 2, rects.tree.y + 2);
    assert_eq!(h.app.focus, Pane::Tree);
    assert!(!h.app.editor_searching);
    assert!(h.app.key_prefix.is_empty());

    // Await-char state clears on PageSwitch.
    let rects = h.rects();
    h.left_click(rects.editor.x + 2, rects.editor.y + 2);
    assert_eq!(h.app.focus, Pane::Editor);
    h.key(KeyCode::Char('f'));
    assert!(h.app.await_char.is_some());
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    assert!(h.app.await_char.is_none());
    assert!(h.app.key_prefix.is_empty());

    // Grid/tree prefixes clear on focus and page switches.
    h.alt('1');
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);
    h.key(KeyCode::Char('g'));
    assert!(h.app.grid_prefix);
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    assert!(!h.app.grid_prefix);
    h.alt('1');
    h.ctrl('w').key(KeyCode::Char('h'));
    assert_eq!(h.app.focus, Pane::Tree);
    h.key(KeyCode::Char('g'));
    assert!(h.app.tree_prefix);
    let rects = h.rects();
    h.left_click(rects.editor.x + 2, rects.editor.y + 2);
    assert!(!h.app.tree_prefix);

    // Space prefix clears on a mouse-down that does not change focus
    // (dragging the tree border).
    let rects = h.rects();
    h.left_click(rects.editor.x + 2, rects.editor.y + 2);
    h.key(KeyCode::Char(' '));
    assert!(h.app.space_prefix);
    let border_x = rects.tree.x + rects.tree.width;
    let mid_y = rects.tree.y + rects.tree.height / 2;
    h.left_click(border_x, mid_y);
    assert!(!h.app.space_prefix);

    // Completion closes when focus moves away from the editor.
    h.key(KeyCode::Char('i'));
    h.text("s");
    assert!(h.app.completion.open);
    h.ctrl('w').key(KeyCode::Char('j'));
    assert_eq!(h.app.focus, Pane::Results);
    assert!(!h.app.completion.open);
}

#[test]
fn picker_is_visible_on_non_sql_pages() {
    let mut app = isolated_app();
    app.snippets = Snippets {
        snippets: HashMap::from([(
            "demo".to_owned(),
            Snippet {
                body: "select 1;".into(),
                description: String::new(),
            },
        )]),
    };
    let mut h = Harness::new(app, 100, 30);
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    h.key(KeyCode::Char(' ')).key(KeyCode::Char('s'));
    assert!(h.app.picker.open);
    h.expect_text("snippets").expect_text("demo");
    h.key(KeyCode::Esc);
    assert!(!h.app.picker.open);
    assert_eq!(h.app.page, Page::History);
    h.expect_no_text("snippets");
}

#[test]
fn grid_search_start_clears_previous_query() {
    let mut h = Harness::new(database_app(), 140, 35);
    h.ctrl('w').key(KeyCode::Char('j'));
    h.key(KeyCode::Char('/'));
    h.text("Ada");
    assert_eq!(h.app.grid.query, "Ada");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.grid.query, "Ada");
    assert_eq!(h.app.grid.row, 0);
    h.key(KeyCode::Char('/'));
    assert!(h.app.grid_searching);
    assert!(h.app.grid.query.is_empty());
    h.key(KeyCode::Esc);
    assert!(h.app.grid.query.is_empty());
}

#[test]
fn settings_main_mouse_rows_start_inside_the_border() {
    let mut h = Harness::default_at(100, 30);
    h.alt('4');
    assert_eq!(h.app.page, Page::Settings);
    let rects = h.rects();
    h.left_click(rects.main.x + 2, rects.main.y + 1);
    assert_eq!(h.app.focus, Pane::Results);
    assert_eq!(h.app.settings_selected, 0);
    h.left_click(rects.main.x + 2, rects.main.y + 3);
    assert_eq!(h.app.settings_selected, 1);
    h.left_click(rects.main.x + 2, rects.main.y + 7);
    assert_eq!(h.app.settings_selected, 3);
}

#[test]
fn clipboard_changes_only_on_explicit_grid_copy() {
    let mut h = Harness::new(database_app(), 100, 30);
    let rects = h.rects();
    h.left_click(rects.results.x + 3, rects.results.y + 3);
    assert_eq!(h.app.focus, Pane::Results);

    // Navigating the grid/editor before any copy must leave the clipboard alone.
    h.key(KeyCode::Char('j'));
    h.key(KeyCode::Char('k'));
    h.key(KeyCode::Char('h'));
    h.key(KeyCode::Char('l'));
    h.key(KeyCode::Char('G'));
    h.key(KeyCode::Char('g')).key(KeyCode::Char('g'));
    h.mouse(
        MouseEventKind::ScrollDown,
        rects.results.x + 3,
        rects.results.y + 3,
    );
    assert!(h.clipboard.is_none());
    assert!(h.app.pending_clipboard.is_none());

    h.key(KeyCode::Char('y'));
    let copied_cell = h.clipboard.clone();
    assert!(copied_cell.is_some());
    assert_eq!(h.app.status_message, "cell copied");
    assert_eq!(h.app.toasts.text(), Some("cell copied"));

    // Further navigation must not overwrite the copied value.
    h.key(KeyCode::Char('j'));
    h.key(KeyCode::Char('G'));
    h.mouse(
        MouseEventKind::ScrollDown,
        rects.results.x + 3,
        rects.results.y + 3,
    );
    h.ctrl('w').key(KeyCode::Char('k'));
    h.text("lh");
    assert_eq!(h.clipboard, copied_cell);

    // Y is another explicit copy and replaces the clipboard.
    h.ctrl('w').key(KeyCode::Char('j'));
    h.key(KeyCode::Char('G')).key(KeyCode::Char('Y'));
    let copied_row = h.clipboard.clone();
    assert!(copied_row.is_some());
    assert_ne!(copied_row, copied_cell);
    assert_eq!(h.app.status_message, "row copied");
    assert_eq!(h.app.toasts.text(), Some("row copied"));
    h.key(KeyCode::Char('j')).key(KeyCode::Char('k'));
    assert_eq!(h.clipboard, copied_row);
}

#[test]
fn help_scrolls_with_keys_and_clamps_after_resize() {
    let mut h = Harness::default_at(80, 12);
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
    assert_eq!(h.app.help_scroll, 0);
    let rows = pgx_ui::help::rows_with_global(&h.app.keymap, &h.app.global_keymap);
    let visible = 12 - 2;
    assert!(rows.len() > visible);
    let first_desc = rows[0].description.clone();
    h.expect_text(&first_desc);

    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.help_scroll, rows.len() - visible);
    let last_desc = rows.last().expect("rows").description.clone();
    h.expect_text(&last_desc);

    h.key(KeyCode::Char('k'));
    assert_eq!(h.app.help_scroll, rows.len() - visible - 1);
    h.key(KeyCode::Char('g'));
    assert_eq!(h.app.help_scroll, 0);
    h.key(KeyCode::Char('j'));
    assert_eq!(h.app.help_scroll, 1);
    h.key(KeyCode::Char('d'));
    assert!(h.app.help_scroll > 1);
    h.key(KeyCode::Char('u'));
    assert!(h.app.help_scroll < 1 + (visible / 2).max(1));
    h.key(KeyCode::Char('g'));
    h.key(KeyCode::PageDown);
    assert_eq!(h.app.help_scroll, visible);
    h.key(KeyCode::PageUp);
    assert_eq!(h.app.help_scroll, 0);

    // Growing the terminal clamps the scroll position back into range.
    h.key(KeyCode::Char('G'));
    assert!(h.app.help_scroll > 0);
    h.resize(80, rows.len() as u16 + 4);
    assert_eq!(h.app.help_scroll, 0);
    h.resize(80, 12);
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.help_scroll, rows.len() - visible);
    h.resize(80, 30);
    assert_eq!(h.app.help_scroll, rows.len().saturating_sub(28));
    h.key(KeyCode::Esc);
    assert!(!h.app.help_open);
    assert_eq!(h.app.help_scroll, 0);
}

#[test]
fn tiny_completion_picker_and_search_popups_clamp_without_panicking() {
    let mut app = isolated_app();
    app.snippets = Snippets {
        snippets: HashMap::from([(
            "demo".to_owned(),
            Snippet {
                body: "select 1;".into(),
                description: String::new(),
            },
        )]),
    };
    let mut h = Harness::new(app, 80, 24);
    h.key(KeyCode::Char('i'));
    h.text("se");
    assert!(h.app.completion.open);

    h.resize(20, 7);
    let screen = h.screen();
    assert!(!screen.contains("terminal too small"));
    assert!(screen.chars().any(|ch| !ch.is_whitespace()));
    h.resize(10, 4);
    assert!(h.screen().contains("pgx: term"));
    h.resize(20, 7);
    assert!(!h.screen().contains("terminal too small"));
    h.key(KeyCode::Esc);
    assert_eq!(h.app.editor.mode, pgx_edit::mode::Mode::Normal);

    h.key(KeyCode::Char(' ')).key(KeyCode::Char('s'));
    assert!(h.app.picker.open);
    h.resize(20, 7);
    assert!(!h.screen().contains("terminal too small"));
    assert!(h.screen().chars().any(|ch| !ch.is_whitespace()));
    h.resize(10, 4);
    assert!(h.screen().contains("pgx: term"));
    h.resize(20, 7);
    h.key(KeyCode::Esc);
    assert!(!h.app.picker.open);

    h.key(KeyCode::Char('/'));
    assert!(h.app.editor_searching);
    h.resize(20, 7);
    assert!(h.screen().contains("search"));
    h.resize(10, 4);
    assert!(h.screen().contains("pgx: term"));
    h.resize(20, 7);
    h.key(KeyCode::Esc);
    assert!(!h.app.editor_searching);
    h.resize(80, 24);
    h.expect_text("Query");
}

#[test]
fn short_and_tall_terminals_clamp_grid_tree_history_and_pager_to_actual_heights() {
    // Results grid: G keeps the last row visible without blank space.
    let mut app = isolated_app();
    let mut set = ResultSet::new("SELECT 40".into(), Duration::from_secs(0));
    set.columns = vec!["n".into()];
    for index in 0..40 {
        set.rows.push(vec![Some(format!("{index:02}"))]);
    }
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(1),
        txn: "idle".into(),
        sql: Some("select n".into()),
    }));
    let mut h = Harness::new(app, 80, 16);
    h.ctrl('w').key(KeyCode::Char('j'));
    let visible = h
        .rects()
        .results
        .height
        .saturating_sub(2)
        .saturating_sub(1)
        .max(1) as usize;
    assert!(visible < 40);
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.grid.row, 39);
    assert_eq!(h.app.grid.top, 40 - visible);
    h.expect_text("39");
    h.resize(80, 100);
    let tall_visible = h
        .rects()
        .results
        .height
        .saturating_sub(2)
        .saturating_sub(1)
        .max(1) as usize;
    assert!(tall_visible >= 40);
    assert_eq!(h.app.grid.top, 0);
    assert_eq!(h.app.grid.row, 39);
    h.resize(80, 16);
    assert_eq!(h.app.grid.top, 40 - visible);

    // Schema tree: G keeps the last node visible and tall resize clears top.
    let mut app = tree_app();
    let nodes: Vec<_> = (0..30)
        .map(|index| {
            make_node(
                format!("public.t{index:02}"),
                Some("public".into()),
                NodeKind::Table,
                format!("t{index:02}"),
                true,
            )
        })
        .collect();
    app.reduce(Action::DbEvent(DbEvent::CatalogChildren {
        parent_id: "public".into(),
        nodes,
    }));
    let mut h = Harness::new(app, 80, 12);
    h.ctrl('w').key(KeyCode::Char('h'));
    let visible = h.rects().tree.height.saturating_sub(2).max(1) as usize;
    let rows_len = h.app.tree.visible().len();
    assert!(rows_len > visible);
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.tree.selected, "public.t29");
    assert_eq!(h.app.tree.top, rows_len - visible);
    let selected_index = h
        .app
        .tree
        .visible()
        .iter()
        .position(|(id, _)| id == "public.t29")
        .expect("selected row");
    assert!(selected_index >= h.app.tree.top);
    assert!(selected_index < h.app.tree.top + visible);
    h.resize(80, 60);
    let tall_visible = h.rects().tree.height.saturating_sub(2).max(1) as usize;
    assert_eq!(h.app.tree.top, rows_len.saturating_sub(tall_visible));
    h.resize(80, 12);
    assert_eq!(h.app.tree.top, rows_len - visible);

    // History sidebar uses the actual sidebar height.
    let mut app = isolated_app();
    for index in 0..30 {
        app.history.record(HistoryEntry {
            sql: format!("select {index}"),
            connection: "dev".into(),
            at: 1_700_000_000 + index,
            duration_ms: 1,
            success: true,
            error: None,
            rows: None,
            pinned: false,
        });
    }
    let mut h = Harness::new(app, 80, 12);
    h.alt('2');
    assert_eq!(h.app.page, Page::History);
    let visible = h.rects().tree.height.saturating_sub(2).max(1) as usize;
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.history_selected, 29);
    assert_eq!(h.app.history_top, 30 - visible);
    h.resize(80, 60);
    let tall_visible = h.rects().tree.height.saturating_sub(2).max(1) as usize;
    assert_eq!(h.app.history_top, 30usize.saturating_sub(tall_visible));

    // Pager G and scrolling match the rendered terminal height.
    let mut app = isolated_app();
    let mut set = ResultSet::new("SELECT 100".into(), Duration::from_secs(0));
    set.columns = vec!["line".into()];
    for index in 0..100 {
        set.rows.push(vec![Some(format!("row {index:02}"))]);
    }
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(1),
        txn: "idle".into(),
        sql: Some("select line".into()),
    }));
    let mut h = Harness::new(app, 80, 12);
    h.ctrl('w').key(KeyCode::Char('j')).key(KeyCode::Char('P'));
    assert!(h.app.pager.open);
    let pager_visible = 12 - 2;
    let total = h.app.pager.line_count();
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.pager.top, total - pager_visible);
    h.expect_text("row 99");
    h.key(KeyCode::Char('k'));
    assert_eq!(h.app.pager.top, total - pager_visible - 1);
    h.resize(80, 30);
    assert_eq!(h.app.pager.top, total.saturating_sub(28));
    h.key(KeyCode::Char('G'));
    assert_eq!(h.app.pager.top, total - 28);
    h.expect_text("row 99");
}

#[test]
fn batch_done_records_meta_batch_history() {
    let mut h = Harness::new(database_app(), 100, 30);
    h.app.editor = EditorState::new("\\echo hello");
    h.app.reduce(Action::Run(true));
    assert!(h.app.pending_history.is_some());
    h.app.reduce(Action::DbEvent(DbEvent::BatchDone {
        sets: Vec::new(),
        elapsed: Duration::from_millis(4),
        txn: "Idle".into(),
        vars: Box::new(Vars::default()),
        error: None,
        last_sql: None,
        cancelled: false,
        output_file: None,
    }));
    let entries = h.app.history.entries();
    assert!(!entries.is_empty());
    let last = entries.last().expect("history entry");
    assert_eq!(last.sql, "\\echo hello");
    assert!(last.success);
    assert_eq!(last.duration_ms, 4);

    // Failed meta batch is recorded as failed too.
    h.app.editor = EditorState::new("\\echo bye");
    h.app.reduce(Action::Run(true));
    h.app.reduce(Action::DbEvent(DbEvent::BatchDone {
        sets: Vec::new(),
        elapsed: Duration::from_millis(2),
        txn: "Idle".into(),
        vars: Box::new(Vars::default()),
        error: Some("boom".into()),
        last_sql: None,
        cancelled: false,
        output_file: None,
    }));
    let last = h.app.history.entries().last().expect("history entry");
    assert_eq!(last.sql, "\\echo bye");
    assert!(!last.success);
    h.tick();
}

#[test]
fn grid_copy_null_cell_and_cancel_preserve_status() {
    let mut h = Harness::new(database_app(), 100, 30);
    h.ctrl('w').key(KeyCode::Char('j'));
    h.key(KeyCode::Char('j'));
    h.key(KeyCode::Char('l'));
    h.key(KeyCode::Char('l'));
    assert_eq!((h.app.grid.row, h.app.grid.col), (1, 2));
    assert!(h.app.results[0].rows[1][2].is_none());

    h.key(KeyCode::Char('y'));
    assert_eq!(h.app.status_message, "NULL cell");
    assert_eq!(h.clipboard.as_deref(), Some(h.app.grid.null_text.as_str()));

    h.app.status_message = "query failed: boom".into();
    h.key(KeyCode::Esc);
    assert_eq!(h.app.status_message, "query failed: boom");
    h.app.status_message = "3 rows".into();
    h.key(KeyCode::Esc);
    assert_eq!(h.app.status_message, "3 rows");
    h.tick();
}

#[test]
fn toast_renders_until_expiry_cycle() {
    let mut h = Harness::default_at(100, 30);
    h.app.toasts.show("job done", 2);
    h.tick();
    h.expect_text("job done");
    h.tick();
    h.expect_text("job done");
    h.tick();
    h.expect_no_text("job done");
}

#[test]
fn read_only_toggles_queue_server_enforcement() {
    let mut h = Harness::default_at(100, 30);
    h.key(KeyCode::Char(':'))
        .text("set read-only on")
        .key(KeyCode::Enter);
    assert!(h.app.read_only);
    assert_eq!(h.app.pending_read_only, Some(true));
    h.app.pending_read_only = None;

    h.alt('4');
    for _ in 0..3 {
        h.key(KeyCode::Char('j'));
    }
    assert_eq!(h.app.settings_selected, 3);
    h.key(KeyCode::Enter);
    assert!(!h.app.read_only);
    assert_eq!(h.app.pending_read_only, Some(false));
    h.app.pending_read_only = None;
    h.key(KeyCode::Enter);
    assert!(h.app.read_only);
    assert_eq!(h.app.pending_read_only, Some(true));
}

#[test]
fn follow_editor_horizontal_scroll_uses_dynamic_gutter_width() {
    let mut app = isolated_app();
    let text = (0..1100)
        .map(|index| format!("line{index:04} {}", "x".repeat(80)))
        .collect::<Vec<_>>()
        .join("\n");
    app.editor = EditorState::new(&text);
    app.term_size = (80, 30);
    let line = 1000;
    let head = app.editor.buffer.line_end(line);
    app.editor
        .set_selection(pgx_edit::selection::Selection::point(head));
    app.reduce(Action::Tick);
    let rects = pgx_ui::layout::compute(
        Rect::new(0, 0, app.term_size.0, app.term_size.1),
        &app.layout,
    );
    let inner_w = usize::from(rects.editor.width.saturating_sub(2)).max(1);
    let gutter = pgx_ui::editor::gutter_width(app.editor.buffer.line_count());
    assert_eq!(gutter, 5);
    let text_w = inner_w.saturating_sub(gutter).max(1);
    let col = app.editor.buffer.visual_column(head);
    let expected = (col + 1).saturating_sub(text_w).min(
        app.editor
            .buffer
            .line_visual_width(line)
            .max(col + 1)
            .saturating_sub(text_w),
    );
    assert_eq!(app.editor.left_col, expected);
    let old_gutter_expected = (col + 1)
        .saturating_sub(inner_w.saturating_sub(4).max(1))
        .min(
            app.editor
                .buffer
                .line_visual_width(line)
                .max(col + 1)
                .saturating_sub(inner_w.saturating_sub(4).max(1)),
        );
    assert_ne!(app.editor.left_col, old_gutter_expected);
}

fn event_strategy() -> impl Strategy<Value = Event> {
    prop_oneof![
        4 => (0u8..52, 0u8..4).prop_map(|(index, modifier)| {
            let code = match index {
                0 => KeyCode::Esc,
                1 => KeyCode::Enter,
                2 => KeyCode::Tab,
                3 => KeyCode::BackTab,
                4 => KeyCode::Backspace,
                5 => KeyCode::Delete,
                6 => KeyCode::Up,
                7 => KeyCode::Down,
                8 => KeyCode::Left,
                9 => KeyCode::Right,
                10 => KeyCode::Home,
                11 => KeyCode::End,
                12 => KeyCode::PageUp,
                13 => KeyCode::PageDown,
                14..=39 => KeyCode::Char(
                    [
                        'h', 'j', 'k', 'l', 'g', 'G', '0', '$', 'w', 'b', 'e', 'x', 'd', 'c',
                        'y', 'p', 'P', 'u', 'U', 'i', 'a', 'I', 'A', 'o', 'O', 's',
                    ][usize::from(index - 14)],
                ),
                40..=47 => KeyCode::Char(
                    ['1', '2', '3', '4', ' ', ':', '?', '/', '\'', '"', '[', ']', 'f', 't', 'r', 'R', 'n', 'N']
                        [usize::from((index - 40) % 18)],
                ),
                48..=49 => KeyCode::Char(
                    ['中', 'é'][usize::from(index - 48)],
                ),
                50 => KeyCode::F(1),
                _ => KeyCode::Null,
            };
            let modifiers = match modifier {
                0 => KeyModifiers::NONE,
                1 => KeyModifiers::CONTROL,
                2 => KeyModifiers::ALT,
                _ => KeyModifiers::SHIFT,
            };
            Event::Key(KeyEvent::new_with_kind(
                code,
                modifiers,
                KeyEventKind::Press,
            ))
        }),
        1 => (0u16..=120, 0u16..=40, 0u8..4, 0u8..3).prop_map(
            |(column, row, kind, button)| {
                let kind = match kind {
                    0 => MouseEventKind::Down(if button == 0 {
                        MouseButton::Left
                    } else {
                        MouseButton::Right
                    }),
                    1 => MouseEventKind::Up(MouseButton::Left),
                    2 => MouseEventKind::Drag(MouseButton::Left),
                    _ => MouseEventKind::Moved,
                };
                Event::Mouse(MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                })
            },
        ),
        1 => (0u16..=120, 0u16..=40, 0u8..2).prop_map(
            |(column, row, direction)| {
                Event::Mouse(MouseEvent {
                    kind: if direction == 0 {
                        MouseEventKind::ScrollUp
                    } else {
                        MouseEventKind::ScrollDown
                    },
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                })
            },
        ),
        1 => (0u16..=120, 0u16..=40).prop_map(|(w, h)| Event::Resize(w, h)),
        1 => prop::collection::vec(prop::char::range(' ', '~'), 0..24)
            .prop_map(|chars| Event::Paste(chars.into_iter().collect())),
    ]
}

fn script_strategy() -> impl Strategy<Value = Option<Event>> {
    prop_oneof![
        8 => event_strategy().prop_map(Some),
        1 => Just(None),
    ]
}

#[test]
fn new_modal_overlays_render_and_route_input() {
    let mut app = isolated_app();
    let mut set = ResultSet::new("SELECT 1".into(), Duration::from_secs(1));
    set.columns = vec!["id".into()];
    set.rows = vec![vec![Some("1".into())]];
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(5),
        txn: "idle".into(),
        sql: Some("select id from users".into()),
    }));
    app.connected = true;
    let mut h = Harness::new(app, 100, 30);

    // Dangerous statement modal.
    h.app.editor = EditorState::new("drop table users");
    h.key_mod(KeyCode::Enter, KeyModifiers::ALT);
    assert!(h.app.pending_confirm.is_some());
    h.expect_text("confirm dangerous statement")
        .expect_text("y / Enter run");
    h.key(KeyCode::Char('n'));
    assert!(h.app.pending_confirm.is_none());

    // Export dialog.
    h.key(KeyCode::Char(':')).key(KeyCode::Char('e'));
    for ch in "xport".chars() {
        h.key(KeyCode::Char(ch));
    }
    h.key(KeyCode::Enter);
    assert!(h.app.export_dialog.is_some());
    h.expect_text("export results").expect_text("format: CSV");
    h.key(KeyCode::Esc);
    assert!(h.app.export_dialog.is_none());

    // Copy wizard.
    h.key(KeyCode::Char(':')).key(KeyCode::Char('c'));
    for ch in "opywizard".chars() {
        h.key(KeyCode::Char(ch));
    }
    h.key(KeyCode::Enter);
    assert!(h.app.copy_wizard.is_some());
    h.expect_text("copy wizard").expect_text("direction (i/e)");
    h.key(KeyCode::Esc);

    // Snippet manager list + edit.
    h.key(KeyCode::Char(':')).key(KeyCode::Char('s'));
    for ch in "nippets manage".chars() {
        h.key(KeyCode::Char(ch));
    }
    h.key(KeyCode::Enter);
    assert!(h.app.snippet_manager.is_some());
    h.key(KeyCode::Char('n')).key(KeyCode::Char('k'));
    h.expect_text("new snippet").expect_text("name:");
    h.key(KeyCode::Esc).key(KeyCode::Esc);
    assert!(h.app.snippet_manager.is_none());

    // Keymap editor.
    h.app.reduce(Action::KeymapEditorOpen);
    h.key(KeyCode::Char('j'));
    h.expect_text("keymap editor").expect_text("rebind");
    h.key(KeyCode::Esc);
    assert!(h.app.keymap_editor.is_none());

    // Macro manager.
    h.app.reduce(Action::MacroManagerOpen);
    h.tick();
    h.expect_text("macro manager").expect_text("not recording");
    h.key(KeyCode::Esc);

    // Connecting banner and cancel.
    h.app.connecting = true;
    h.app.connect_started = Some(Instant::now());
    h.app.connect_label = "localhost".into();
    h.app.dirty = true;
    h.tick();
    h.expect_text("connecting to localhost")
        .expect_text("Esc cancel");
    h.key(KeyCode::Esc);
    assert!(h.app.pending_cancel_connect);

    // Invalid geometry still never panics with overlays.
    h.send(Event::Resize(12, 5));
    h.app
        .reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
    h.tick();
}

#[test]
fn key_release_and_repeat_events_do_not_route() {
    let mut h = Harness::default_at(80, 24);
    for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
        h.send(Event::Key(KeyEvent::new_with_kind(
            KeyCode::Char('?'),
            KeyModifiers::NONE,
            kind,
        )));
        assert!(!h.app.help_open, "{kind:?} must not open help");
    }
    h.key(KeyCode::Char('?'));
    assert!(h.app.help_open);
}

#[test]
fn cancel_during_streaming_ignores_late_chunks() {
    let mut state = AppState {
        connected: true,
        running: true,
        ..AppState::default()
    };
    state.reduce(Action::DbEvent(DbEvent::ResultChunk(
        pgx_db::exec::ResultChunk {
            columns: vec!["n".into()],
            rows: vec![vec![Some("1".into())]],
            row_count: 1,
            truncated: false,
        },
    )));
    assert!(state.streaming_result);
    assert_eq!(state.results[0].rows.len(), 1);
    state.reduce(Action::CancelQuery);
    assert_eq!(state.status_message, "cancelling");
    state.reduce(Action::DbEvent(DbEvent::Cancelled));
    assert!(!state.running && !state.streaming_result);
    let before = state.results[0].rows.len();
    state.reduce(Action::DbEvent(DbEvent::ResultChunk(
        pgx_db::exec::ResultChunk {
            columns: vec!["n".into()],
            rows: vec![vec![Some("stale".into())]],
            row_count: 2,
            truncated: false,
        },
    )));
    assert_eq!(state.results[0].rows.len(), before);
    assert_eq!(state.status_message, "cancelled");
}

#[test]
fn session_helper_accepts_only_current_events() {
    assert!(crate::session_matches(7, 7));
    assert!(!crate::session_matches(7, 6));
    assert!(!crate::session_matches(7, 8));
}

#[test]
fn unicode_combining_emoji_tabs_and_long_cells_stay_in_bounds() {
    let mut app = database_app();
    let mut set = ResultSet::new("SELECT 4".into(), Duration::from_millis(1));
    set.columns = vec!["kind".into(), "value".into()];
    set.rows = vec![
        vec![Some("combining".into()), Some("e\u{301}".into())],
        vec![Some("emoji".into()), Some("👩‍👩‍👧‍👦".into())],
        vec![Some("tab".into()), Some("a\tb".into())],
        vec![Some("long".into()), Some("x".repeat(120))],
    ];
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(1),
        txn: "Idle".into(),
        sql: Some("select * from unicode_fixture".into()),
    }));
    let h = Harness::new(app, 30, 20);
    h.expect_text("combining");
    for line in h.screen().lines() {
        let width = unicode_width::UnicodeWidthStr::width(line);
        assert!(width <= 30, "line width {width} > 30: {line:?}");
    }
    h.snap("golden_unicode_combining_30x20");
}

#[test]
fn visual_theme_tokens_drive_status_focus_and_error_cells() {
    for name in [
        "vscode",
        "petrol",
        "nord",
        "tokyo",
        "catppuccin",
        "terminal",
    ] {
        let mut h = Harness::new(database_app(), 80, 24);
        h.app.theme = pgx_ui::theme::Theme::builtin(name);
        h.app.theme_name = name.into();
        h.app.dirty = true;
        h.tick();
        let theme = h.app.theme.clone();
        assert!(
            h.has_colors(theme.on_status(), theme.status()),
            "{name}: no status-bar cell with on_status/status colors\n{}",
            h.screen()
        );
        let rects = h.rects();
        assert_eq!(
            h.bg_at(rects.results.x + 1, rects.results.y + 1),
            theme.background(),
            "{name}: results background"
        );
        h.expect_fg(
            rects.editor.x,
            rects.editor.y,
            theme.accent(),
            "focused editor border",
        );
        h.expect_fg(
            rects.results.x,
            rects.results.y,
            theme.border(),
            "unfocused results border",
        );

        h.app.reduce(Action::Focus(Pane::Results));
        h.tick();
        h.expect_fg(
            rects.editor.x,
            rects.editor.y,
            theme.border(),
            "unfocused editor border",
        );
        h.expect_fg(
            rects.results.x,
            rects.results.y,
            theme.accent(),
            "focused results border",
        );

        h.app.connection_lost = true;
        h.app.dirty = true;
        h.tick();
        let banner_x = (80 - 72) / 2;
        let banner_y = rects.tabs.y + rects.tabs.height;
        h.expect_fg(
            banner_x,
            banner_y,
            theme.error(),
            "connection banner border",
        );

        h.app.pending_confirm = Some(crate::action::RunRequest {
            sql: "delete from users".into(),
            start: 0,
        });
        h.app.connection_lost = false;
        h.app.dirty = true;
        h.tick();
        assert!(
            h.has_fg(theme.error()),
            "{name}: danger modal has no error-colored text"
        );
    }
}

#[test]
fn visual_design_directions_render_distinct_surfaces() {
    for design in pgx_ui::design::DESIGNS {
        let mut app = database_app();
        app.reduce(Action::SetMode(Mode::Command));
        for ch in format!("design {}", design.name).chars() {
            app.reduce(Action::CommandInsert(ch));
        }
        app.reduce(Action::CommandSubmit);
        let h = Harness::new(app, 80, 24);
        let theme = h.app.theme.clone();
        assert_eq!(h.app.theme_name, design.name);
        assert_eq!(h.app.layout.tree_width, design.tree_width);
        assert_eq!(h.app.layout.editor_height, design.editor_height);
        assert_eq!(h.app.grid.zebra, design.zebra);
        assert_eq!(h.app.grid.show_rownums, design.row_numbers);
        assert_eq!(h.app.casual_editing, design.casual);
        assert_eq!(h.app.layout.compact, design.compact);
        assert_eq!(h.rects().hint.height, if design.compact { 0 } else { 1 });
        assert_eq!(h.app.theme.chrome, design.chrome);
        assert_eq!(h.app.theme.border_type(), design.theme().border_type());
        let corner = h.rects().editor;
        let expected = match design.chrome {
            "rounded" => "╭",
            "double" => "╔",
            _ => "┌",
        };
        assert_eq!(h.cell(corner.x, corner.y).symbol(), expected);
        assert!(h.has_colors(theme.on_status(), theme.status()));
        h.snap(&format!("golden_design_{}_80x24", design.name));
    }
}

#[test]
fn visual_design_picker_previews_at_standard_and_tiny_sizes() {
    let open_picker = |down: bool| {
        let mut app = database_app();
        app.reduce(Action::SetMode(Mode::Command));
        for ch in "designs".chars() {
            app.reduce(Action::CommandInsert(ch));
        }
        app.reduce(Action::CommandSubmit);
        if down {
            app.reduce(Action::PickerMove(true));
        }
        app
    };
    let h = Harness::new(open_picker(true), 80, 24);
    assert_eq!(h.app.picker_mode, crate::action::PickerMode::Designs);
    assert_eq!(h.app.theme_name, "atrium");
    h.snap("golden_design_picker_80x24");
    let h = Harness::new(open_picker(false), 20, 8);
    h.snap("golden_tiny_design_picker_20x8");
}

#[test]
fn visual_golden_surfaces_at_standard_small_and_tiny_sizes() {
    let h = Harness::default_at(80, 24);
    h.snap("golden_boot_80x24");

    let mut h = Harness::default_at(80, 24);
    h.key(KeyCode::Char('?'));
    h.snap("golden_help_80x24");

    let mut h = Harness::default_at(80, 24);
    h.key(KeyCode::Char(' '));
    h.snap("golden_space_menu_80x24");

    let h = Harness::new(database_app(), 80, 24);
    h.expect_text("Ada").snap("golden_results_80x24");
    let h = Harness::new(database_app(), 40, 12);
    h.snap("golden_results_40x12");
    let h = Harness::new(database_app(), 10, 4);
    h.snap("golden_results_10x4");

    let mut h = Harness::new(database_app(), 80, 24);
    h.alt('2');
    h.snap("golden_history_80x24");
    h.alt('3');
    h.snap("golden_connections_80x24");
    h.alt('4');
    h.snap("golden_settings_80x24");
    h.alt('5');
    h.snap("golden_schema_80x24");

    let mut h = Harness::new(database_app(), 80, 24);
    h.app
        .reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
    h.tick();
    h.snap("golden_export_dialog_80x24");

    let fixture_dir = std::path::Path::new("target/golden-copy-wizard");
    std::fs::create_dir_all(fixture_dir).unwrap();
    std::fs::write(
        fixture_dir.join("export.csv"),
        "id,name,note\n\
         1,Ada,\"{\"\"role\":\"\"admin\",\"\"active\":true}\"\n\
         2,Grace,\n\
         3,Linus,日本語\n",
    )
    .unwrap();
    let mut h = Harness::new(database_app(), 80, 24);
    h.app.recent_export_dirs = vec!["target/golden-copy-wizard".into()];
    h.app.reduce(Action::CopyWizardOpen);
    h.tick();
    h.snap("golden_copy_wizard_80x24");

    let mut h = Harness::new(database_app(), 80, 24);
    h.app.reduce(Action::SnippetManagerOpen);
    h.tick();
    h.snap("golden_snippet_manager_80x24");

    let mut h = Harness::new(database_app(), 80, 24);
    h.app.reduce(Action::KeymapEditorOpen);
    h.tick();
    h.snap("golden_keymap_editor_80x24");

    let mut h = Harness::new(database_app(), 80, 24);
    h.app.reduce(Action::MacroManagerOpen);
    h.tick();
    h.snap("golden_macro_manager_80x24");

    let mut h = Harness::new(database_app(), 80, 24);
    h.app.pending_confirm = Some(crate::action::RunRequest {
        sql: "delete from users".into(),
        start: 0,
    });
    h.tick();
    h.snap("golden_danger_confirm_80x24");

    let mut h = Harness::new(database_app(), 80, 24);
    h.app.connecting = true;
    h.app.connect_started = Some(Instant::now());
    h.app.connect_label = "localhost".into();
    h.app.dirty = true;
    h.tick();
    h.snap("golden_connecting_banner_80x24");
}

#[test]
fn visual_golden_pages_and_overlays_at_tiny_size() {
    let mut h = Harness::new(database_app(), 20, 8);
    h.alt('2');
    h.snap("golden_tiny_history_20x8");
    h.alt('3');
    h.snap("golden_tiny_connections_20x8");
    h.alt('4');
    h.snap("golden_tiny_settings_20x8");
    h.alt('5');
    h.snap("golden_tiny_schema_20x8");

    let mut h = Harness::new(database_app(), 20, 8);
    h.key(KeyCode::Char(' '));
    h.snap("golden_tiny_space_menu_20x8");

    for (label, action) in [
        (
            "golden_tiny_export_dialog_20x8",
            Action::ExportDialogOpen(pgx_db::export::Format::Csv),
        ),
        ("golden_tiny_copy_wizard_20x8", Action::CopyWizardOpen),
        (
            "golden_tiny_snippet_manager_20x8",
            Action::SnippetManagerOpen,
        ),
        ("golden_tiny_keymap_editor_20x8", Action::KeymapEditorOpen),
        ("golden_tiny_macro_manager_20x8", Action::MacroManagerOpen),
    ] {
        let mut h = Harness::new(database_app(), 20, 8);
        h.app.reduce(action);
        h.tick();
        h.snap(label);
    }

    let mut h = Harness::new(database_app(), 20, 8);
    h.app.pending_confirm = Some(crate::action::RunRequest {
        sql: "delete from users".into(),
        start: 0,
    });
    h.tick();
    h.snap("golden_tiny_danger_confirm_20x8");

    let mut h = Harness::new(database_app(), 20, 8);
    h.app.connecting = true;
    h.app.connect_started = Some(Instant::now());
    h.app.connect_label = "localhost".into();
    h.app.dirty = true;
    h.tick();
    h.snap("golden_tiny_connecting_banner_20x8");
}

#[tokio::test]
async fn live_db_tui_events_stream_results_transactions_and_errors() {
    let Ok(url) = std::env::var("PGX_TEST_URL") else {
        return;
    };
    let config = ConnectionConfig::from_url(&url).expect("valid PGX_TEST_URL");
    let connection = DbConnection::connect(&config)
        .await
        .expect("connect PGX_TEST_URL");
    let mut chunks = Vec::new();
    let sets = connection
        .run_streaming("select generate_series(1, 5) as n", 3, 2, |chunk| {
            chunks.push(chunk);
        })
        .await
        .expect("streaming query succeeds");
    assert_eq!(chunks.len(), 2);
    let mut state = AppState {
        connected: true,
        running: true,
        ..isolated_app()
    };
    for chunk in chunks {
        state.reduce(Action::DbEvent(DbEvent::ResultChunk(chunk)));
    }
    assert!(state.streaming_result);
    assert_eq!(state.results[0].rows.len(), 3);
    assert!(state.results[0].truncated);
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets,
        elapsed: Duration::from_millis(1),
        txn: "Idle".into(),
        sql: Some("select generate_series(1, 5) as n".into()),
    }));
    assert!(!state.streaming_result);
    assert!(!state.running);

    let empty = connection
        .run("select 1 as a, 'x' as b where false", 10)
        .await
        .expect("zero-row query");
    assert_eq!(empty[0].columns, ["a", "b"]);
    assert!(empty[0].rows.is_empty());

    let _ = connection.run("begin", 10).await.expect("begin");
    assert_eq!(connection.transaction_status(), "InTransaction");
    let rows = connection
        .run("select generate_series(1, 2)", 10)
        .await
        .expect("select in transaction");
    assert_eq!(rows[0].rows.len(), 2);
    assert_eq!(connection.transaction_status(), "InTransaction");
    let _ = connection.run("rollback", 10).await.expect("rollback");
    assert_eq!(connection.transaction_status(), "Idle");

    let error = connection
        .run("select * from pgx_missing_table_for_tui_test", 10)
        .await
        .expect_err("missing table must fail");
    assert!(error.message().contains("does not exist"), "{error:?}");
    let position = error.position().expect("mapped error position");
    state.reduce(Action::DbEvent(DbEvent::Error {
        message: error.message().to_owned(),
        position: Some(position),
        buffer_start: 0,
        txn: connection.transaction_status(),
    }));
    assert_eq!(state.error_caret, Some(position));
    let usable = connection
        .run("select 1", 10)
        .await
        .expect("connection usable after error");
    assert_eq!(usable[0].rows.len(), 1);
}

#[test]
#[ignore = "performance budget check; run with --ignored"]
fn performance_100k_row_scroll_and_render_budget() {
    let mut app = database_app();
    let mut set = ResultSet::new("SELECT 100000".into(), Duration::from_millis(1));
    set.columns = vec!["n".into(), "payload".into()];
    set.rows = (0..100_000)
        .map(|index| vec![Some(index.to_string()), Some("payload row".into())])
        .collect();
    app.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![set],
        elapsed: Duration::from_millis(1),
        txn: "Idle".into(),
        sql: Some("select * from big".into()),
    }));
    app.focus = Pane::Results;
    let mut h = Harness::new(app, 120, 40);
    let started = Instant::now();
    for _ in 0..200 {
        h.key(KeyCode::PageDown);
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "100k-row scroll/render took {:?}",
        started.elapsed()
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn arbitrary_cycles_never_panic_and_keep_invariants(
        events in prop::collection::vec(script_strategy(), 1..80),
    ) {
        let mut h = Harness::new(database_app(), 80, 24);
        for event in events {
            let control = match event {
                Some(ev) => h.send(ev),
                None => {
                    h.tick();
                    if h.app.quit { Control::Quit } else { Control::Continue }
                }
            };
            h.check_invariants();
            if control == Control::Quit {
                break;
            }
        }
    }

    #[test]
    fn arbitrary_events_on_all_pages_keep_invariants(
        events in prop::collection::vec(script_strategy(), 1..80),
        page in 1u8..=4,
    ) {
        let mut app = tree_app();
        if page == 2 {
            app.reduce(Action::DbEvent(DbEvent::CatalogDetail {
                id: "public.users".into(),
                text: "Table \"public.users\"\nColumns:\n id integer".into(),
            }));
        }
        if page == 3 {
            app.snippets = Snippets {
                snippets: HashMap::from([(
                    "demo".into(),
                    Snippet {
                        body: "select 1;".into(),
                        description: String::new(),
                    },
                )]),
            };
        }
        let mut h = Harness::new(app, 80, 24);
        let key = KeyEvent::new_with_kind(
            KeyCode::Char(char::from(b'0' + page)),
            KeyModifiers::ALT,
            KeyEventKind::Press,
        );
        h.send(Event::Key(key));
        for event in events {
            let control = match event {
                Some(ev) => h.send(ev),
                None => {
                    h.tick();
                    if h.app.quit { Control::Quit } else { Control::Continue }
                }
            };
            h.check_invariants();
            if control == Control::Quit {
                break;
            }
        }
    }
}
