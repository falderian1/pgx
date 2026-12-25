use super::{Action, AppState, Mode, PickerMode, parse_row_assignments};
use pgx_db::config::SslMode;
use pgx_db::connections::SavedConnection;
use pgx_db::exec::DbEvent;
use pgx_db::result::ResultSet;
use pgx_ui::layout::Pane;
use pgx_ui::pages::{
    CONN_NAME, CONN_PASSWORD, CONN_PORT, CONN_SSL, CONN_URL, CONN_USER, Page, PanelTab,
};

#[test]
fn focus_switches_and_clears_prefix() {
    let mut state = AppState::default();
    state.reduce(Action::PanePrefix);
    state.reduce(Action::Focus(Pane::Tree));
    assert_eq!(state.focus, Pane::Tree);
    assert!(!state.pane_prefix);
}

#[test]
fn focus_cycle_walks_panes_both_ways() {
    let mut state = AppState::default();
    state.reduce(Action::FocusCycle(false));
    assert_eq!(state.focus, Pane::Results);
    state.reduce(Action::FocusCycle(false));
    assert_eq!(state.focus, Pane::Tree);
    state.reduce(Action::FocusCycle(false));
    assert_eq!(state.focus, Pane::Editor);
    state.reduce(Action::FocusCycle(true));
    assert_eq!(state.focus, Pane::Tree);
}

#[test]
fn context_hints_follow_mode_pane_and_page() {
    let mut state = AppState::default();
    assert!(state.context_hints().contains("Alt-Enter run"));
    state.editor.set_mode(pgx_edit::mode::Mode::Insert);
    assert!(state.context_hints().contains("complete"));
    state.editor.set_mode(pgx_edit::mode::Mode::Normal);
    state.reduce(Action::Focus(Pane::Results));
    assert!(state.context_hints().contains("inspect"));
    state.reduce(Action::Focus(Pane::Tree));
    assert!(state.context_hints().contains("detail"));
    state.reduce(Action::PageSwitch(Page::History));
    assert!(state.context_hints().contains("Enter open"));
    state.reduce(Action::PageSwitch(Page::Connections));
    assert!(state.context_hints().contains("Enter connect"));
    state.reduce(Action::ConnNew);
    assert!(state.context_hints().contains("edit"));
    state.reduce(Action::PageSwitch(Page::Settings));
    assert!(state.context_hints().contains("adjust"));
    state.reduce(Action::SetMode(Mode::Command));
    assert!(state.context_hints().contains("submit"));
}

#[test]
fn menu_actions_report_when_they_cannot_run() {
    let mut state = AppState::default();
    state.reduce(Action::Run(false));
    assert!(
        state.status_message.contains("not connected"),
        "{}",
        state.status_message
    );
    state.reduce(Action::PagerOpen);
    assert_eq!(state.status_message, "nothing to page — run a query first");
    state.reduce(Action::GridToggleExpanded);
    assert!(
        state.status_message.contains("no results"),
        "{}",
        state.status_message
    );
    state.reduce(Action::GridToggleCollapse);
    assert!(state.grid.collapsed_sets.contains(&0));
    state.reduce(Action::TreeRefresh);
    assert!(
        state.status_message.contains("not connected"),
        "{}",
        state.status_message
    );
    state.reduce(Action::TabSwitch(4));
    assert!(
        state.status_message.contains("no tab 5"),
        "{}",
        state.status_message
    );
    state.reduce(Action::PickerOpenSnippets);
    assert!(
        state.status_message.contains("no snippets"),
        "{}",
        state.status_message
    );
}

#[test]
fn page_switches_and_history_open_inserts_sql() {
    use pgx_db::history::HistoryEntry;
    let mut state = AppState::default();
    state.reduce(Action::PageSwitch(Page::History));
    assert_eq!(state.page, Page::History);
    state.history.record(HistoryEntry {
        sql: "select 42".into(),
        connection: "dev".into(),
        at: 1_700_000_000,
        duration_ms: 3,
        success: true,
        error: None,
        rows: None,
        pinned: false,
    });
    state.reduce(Action::HistoryOpen);
    assert_eq!(state.page, Page::Sql);
    assert_eq!(state.focus, Pane::Editor);
    assert!(state.editor.buffer.text().contains("select 42"));
}

#[test]
fn settings_toggle_and_adjust() {
    let mut state = AppState {
        settings_selected: 4,
        ..AppState::default()
    };
    state.reduce(Action::SettingsToggle);
    assert!(!state.confirm_dangerous);
    // Row 1: sidebar width adjusts and clamps.
    state.settings_selected = 1;
    state.reduce(Action::SettingsAdjust(1));
    assert!(state.layout.tree_width > 0.20);
    state.reduce(Action::SettingsAdjust(100));
    assert_eq!(state.layout.tree_width, 0.45);
    // Row 3: read-only flips.
    state.settings_selected = 3;
    state.reduce(Action::SettingsToggle);
    assert!(state.read_only);
    // Row 0: theme cycles through all built-ins and wraps.
    state.settings_selected = 0;
    state.theme_name = "vscode".into();
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "petrol");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "terminal");
    assert_eq!(state.theme.background(), ratatui::style::Color::Reset);
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "nord");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "tokyo");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "catppuccin");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "beacon");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "atrium");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "velvet");
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "vscode");
    // Row 5: zebra stripes flip.
    state.settings_selected = 5;
    assert!(!state.grid.zebra);
    state.reduce(Action::SettingsToggle);
    assert!(state.grid.zebra);
    state.reduce(Action::SettingsToggle);
    assert!(!state.grid.zebra);
}

#[test]
fn design_command_applies_full_preset_and_persists() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-design-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("pgx").join("config.toml");
    let mut state = AppState {
        config_path: Some(path.clone()),
        layout: pgx_ui::layout::LayoutState {
            maximized: Some(Pane::Tree),
            ..Default::default()
        },
        ..AppState::default()
    };
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "design velvet".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.theme_name, "velvet");
    assert_eq!(
        state.theme.background(),
        ratatui::style::Color::Rgb(0x17, 0x14, 0x26)
    );
    assert_eq!(state.layout.tree_width, 0.22);
    assert_eq!(state.layout.editor_height, 0.58);
    assert_eq!(state.layout.maximized, None);
    assert!(!state.grid.zebra);
    assert!(!state.grid.show_rownums);
    assert!(!state.casual_editing);
    assert!(!state.layout.compact);
    assert!(state.status_message.contains("design: velvet"));
    let saved = crate::config::Config::load_from_path(&path);
    assert_eq!(saved.theme, "velvet");
    assert_eq!(saved.tree_width, 0.22);
    assert_eq!(saved.editor_height, 0.58);
    assert!(!saved.zebra);
    assert!(!saved.row_numbers);
    assert!(!saved.casual);
    assert!(!saved.compact);

    state.reduce(Action::SetMode(Mode::Command));
    for ch in "design atrium".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.theme_name, "atrium");
    assert_eq!(
        state.theme.background(),
        ratatui::style::Color::Rgb(0xF2, 0xF5, 0xF1)
    );
    assert!(state.grid.zebra);
    assert!(state.grid.show_rownums);
    assert!(state.casual_editing);

    state.reduce(Action::SetMode(Mode::Command));
    for ch in "design nope".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.status_message.contains("unknown design: nope"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn design_picker_previews_applies_and_cancels() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-design-picker-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("pgx").join("config.toml");
    let mut state = AppState {
        config_path: Some(path.clone()),
        ..AppState::default()
    };
    let original_theme = state.theme_name.clone();
    let original_layout = (state.layout.tree_width, state.layout.editor_height);
    let original_casual = state.casual_editing;
    let original_compact = state.layout.compact;
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "design".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.picker.open);
    assert_eq!(state.picker_mode, PickerMode::Designs);
    assert!(state.design_preview_original.is_some());
    state.reduce(Action::PickerMove(true));
    assert_eq!(state.theme_name, "atrium");
    assert_eq!(state.layout.tree_width, 0.24);
    assert!(state.grid.zebra);
    assert!(!state.layout.compact);
    assert!(state.status_message.contains("preview design: atrium"));
    assert!(!path.exists());
    state.reduce(Action::PickerMove(false));
    assert_eq!(state.theme_name, "beacon");
    assert!(state.layout.compact);
    state.reduce(Action::PickerCancel);
    assert_eq!(state.theme_name, original_theme);
    assert_eq!(
        (state.layout.tree_width, state.layout.editor_height),
        original_layout
    );
    assert_eq!(state.casual_editing, original_casual);
    assert_eq!(state.layout.compact, original_compact);
    assert!(state.design_preview_original.is_none());
    assert!(!state.picker.open);

    state.reduce(Action::SetMode(Mode::Command));
    for ch in "designs".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.picker_mode, PickerMode::Designs);
    state.reduce(Action::PickerAccept);
    assert_eq!(state.theme_name, "beacon");
    assert_eq!(state.layout.tree_width, 0.16);
    assert!(state.layout.compact);
    assert!(!state.picker.open);
    assert!(state.design_preview_original.is_none());
    let saved = crate::config::Config::load_from_path(&path);
    assert_eq!(saved.theme, "beacon");
    assert!(saved.compact);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_changes_persist_to_config_file() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-settings-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("pgx").join("config.toml");
    let mut state = AppState {
        config_path: Some(path.clone()),
        ..AppState::default()
    };
    state.settings_selected = 0;
    state.reduce(Action::SettingsToggle);
    state.settings_selected = 1;
    state.reduce(Action::SettingsAdjust(2));
    state.settings_selected = 3;
    state.reduce(Action::SettingsToggle);
    state.settings_selected = 4;
    state.reduce(Action::SettingsToggle);
    state.settings_selected = 5;
    state.reduce(Action::SettingsToggle);
    state.settings_selected = 6;
    state.reduce(Action::SettingsToggle);
    state.settings_selected = 7;
    state.reduce(Action::SettingsToggle);
    state.settings_selected = 9;
    state.reduce(Action::SettingsToggle);
    state.reduce(Action::SetTheme("nord".into()));

    let saved = crate::config::Config::load_from_path(&path);
    assert_eq!(saved.theme, "nord");
    assert_eq!(saved.tree_width, state.layout.tree_width);
    assert_eq!(saved.editor_height, state.layout.editor_height);
    assert_eq!(saved.confirm_dangerous, state.confirm_dangerous);
    assert_eq!(saved.read_only, state.read_only);
    assert_eq!(saved.zebra, state.grid.zebra);
    assert_eq!(saved.row_numbers, state.grid.show_rownums);
    assert_eq!(saved.casual, state.casual_editing);
    assert_eq!(saved.compact, state.layout.compact);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_design_row_cycles_full_presets() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-design-row-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("pgx").join("config.toml");
    let mut state = AppState {
        config_path: Some(path.clone()),
        ..AppState::default()
    };
    state.settings_selected = 8;
    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "beacon");
    assert_eq!(state.layout.tree_width, 0.16);
    assert!(state.layout.compact);
    assert_eq!(crate::config::Config::load_from_path(&path).theme, "beacon");

    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "atrium");
    assert!(state.grid.zebra);
    assert!(!state.layout.compact);
    assert_eq!(crate::config::Config::load_from_path(&path).theme, "atrium");

    state.reduce(Action::SettingsToggle);
    assert_eq!(state.theme_name, "velvet");
    assert!(!state.casual_editing);
    assert_eq!(crate::config::Config::load_from_path(&path).theme, "velvet");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn design_picker_selects_active_preset_only() {
    let mut state = AppState::default();
    let velvet = pgx_ui::design::get("velvet").expect("velvet design");
    state.theme = velvet.theme();
    state.theme_name = velvet.name.into();
    velvet.apply_layout(&mut state.layout);
    state.grid.zebra = velvet.zebra;
    state.grid.show_rownums = velvet.row_numbers;
    state.casual_editing = velvet.casual;
    run_command(&mut state, "design");
    assert_eq!(state.picker_mode, PickerMode::Designs);
    assert_eq!(state.picker.selected, 2);
    state.reduce(Action::PickerCancel);
    state.layout.tree_width = 0.30;
    run_command(&mut state, "designs");
    assert_eq!(state.picker.selected, 0);
    state.reduce(Action::PickerCancel);
}

#[test]
fn set_command_handles_compact_and_chrome_settings() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-set-design-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("pgx").join("config.toml");
    let mut state = AppState {
        config_path: Some(path.clone()),
        ..AppState::default()
    };
    run_command(&mut state, "set compact on");
    assert!(state.layout.compact);
    assert!(state.status_message.contains("compact density: on"));
    assert!(crate::config::Config::load_from_path(&path).compact);
    run_command(&mut state, "set compact-density off");
    assert!(!state.layout.compact);
    assert!(!crate::config::Config::load_from_path(&path).compact);

    run_command(&mut state, "set chrome rounded");
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.component("chrome"), Some("rounded"));
    assert!(state.status_message.contains("chrome: rounded"));
    let saved = crate::config::Config::load_from_path(&path);
    assert_eq!(
        saved
            .custom_theme
            .and_then(|theme| theme.component("chrome").map(str::to_owned)),
        Some("rounded".into())
    );
    run_command(&mut state, "set chrome bogus");
    assert!(state.status_message.contains("unknown chrome: bogus"));
    assert_eq!(state.theme.component("chrome"), Some("rounded"));
    run_command(&mut state, "set chrome");
    assert!(state.status_message.contains("usage: :set chrome"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_theme_survives_design_preview_apply_and_return() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-design-custom-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("pgx").join("config.toml");
    let mut state = AppState {
        config_path: Some(path.clone()),
        ..AppState::default()
    };
    run_command(&mut state, "set chrome double");
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.component("chrome"), Some("double"));

    run_command(&mut state, "designs");
    assert_eq!(state.picker_mode, PickerMode::Designs);
    assert_eq!(state.picker.selected, 0);
    state.reduce(Action::PickerMove(true));
    assert_eq!(state.theme_name, "atrium");
    assert_eq!(state.theme.component("chrome"), Some("rounded"));
    state.reduce(Action::PickerCancel);
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.component("chrome"), Some("double"));
    assert!(state.design_preview_original.is_none());

    run_command(&mut state, "design atrium");
    assert_eq!(state.theme_name, "atrium");
    assert_eq!(state.theme.component("chrome"), Some("rounded"));
    let saved = crate::config::Config::load_from_path(&path);
    assert_eq!(saved.theme, "atrium");
    assert_eq!(
        saved
            .custom_theme
            .as_ref()
            .and_then(|theme| theme.component("chrome")),
        Some("double")
    );

    run_command(&mut state, "theme custom");
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.component("chrome"), Some("double"));
    assert_eq!(crate::config::Config::load_from_path(&path).theme, "custom");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_q_quits_and_resets_mode() {
    let mut state = AppState::default();
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "q".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.quit);
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.command.is_empty());
}

#[test]
fn command_unknown_reports_instead_of_silence() {
    let mut state = AppState::default();
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "frobnicate".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.status_message, "unknown command: frobnicate");
    assert!(!state.quit);
}

#[test]
fn command_help_opens_help() {
    let mut state = AppState::default();
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "help".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.help_open);
}

#[test]
fn command_theme_switches_and_reports() {
    let mut state = AppState::default();
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "theme petrol".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.theme_name, "petrol");
    assert_eq!(
        state.theme.accent(),
        pgx_ui::theme::Theme::builtin("petrol").accent()
    );
    assert_eq!(state.status_message, "theme: petrol");
}

#[test]
fn command_set_read_only_toggles() {
    let mut state = AppState::default();
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "set read-only on".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.read_only);
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "set read-only off".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(!state.read_only);
}

#[test]
fn cancel_query_sets_flag() {
    let mut state = AppState {
        running: true,
        ..AppState::default()
    };
    state.reduce(Action::CancelQuery);
    assert!(state.cancel_flag.load(std::sync::atomic::Ordering::SeqCst));
    assert!(!state.pending_cancel);
    assert_eq!(state.status_message, "cancelling");
}

#[test]
fn command_cancel_sets_pending_cancel() {
    let mut state = AppState {
        running: true,
        ..AppState::default()
    };
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "cancel".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.pending_cancel);
    assert_eq!(state.status_message, "cancelling");
}

#[test]
fn command_run_requires_a_connection() {
    let mut state = AppState::default();
    state.reduce(Action::SetMode(Mode::Command));
    for ch in "run".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    // Disconnected: no query starts, but the verb is understood and says why.
    assert!(state.pending_run.is_none());
    assert_ne!(state.status_message, "unknown command: run");
}

#[test]
fn context_menu_accept_copies_the_cell() {
    let mut state = AppState::default();
    state.reduce(Action::ContextOpen { x: 10, y: 5 });
    assert!(state.context.open);
    assert_eq!(state.context.selected_id(), Some("copy_cell"));
    state.reduce(Action::ContextMove(true));
    assert_eq!(state.context.selected_id(), Some("copy_row"));
    state.reduce(Action::ContextMove(false));
    state.reduce(Action::ContextAccept);
    assert!(!state.context.open);
}

#[test]
fn context_menu_escape_closes_without_action() {
    let mut state = AppState::default();
    state.reduce(Action::ContextOpen { x: 1, y: 1 });
    state.reduce(Action::ContextClose);
    assert!(!state.context.open);
    assert!(state.context.items.is_empty());
}

#[test]
fn connections_crud_and_connect() {
    let dir = std::env::temp_dir().join("pgx_conn_crud_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = AppState {
        connections_path: Some(dir.join("connections.toml")),
        ..AppState::default()
    };
    // Create from a pasted URL: n selects the url row, type, Enter fills.
    state.reduce(Action::ConnNew);
    state.reduce(Action::ConnFormStartTyping);
    for ch in "postgres://ada:secret@localhost:5432/app?sslmode=require".chars() {
        state.reduce(Action::ConnFormChar(ch));
    }
    state.reduce(Action::ConnFormStopTyping);
    let form = state.conn_form.as_ref().expect("form filled, not saved");
    assert_eq!(form.values[CONN_NAME], "app");
    assert_eq!(form.values[CONN_USER], "ada");
    assert_eq!(form.values[CONN_PASSWORD], "secret");
    assert_eq!(form.values[CONN_SSL], "require");
    assert_eq!(form.selected, CONN_NAME);
    state.reduce(Action::ConnFormSelect(usize::MAX)); // save row
    state.reduce(Action::ConnFormSave);
    assert!(state.conn_form.is_none(), "saved: {}", state.status_message);
    assert_eq!(state.connections.len(), 1);
    let saved = state.connections.get("app").unwrap();
    assert_eq!(saved.password.as_deref(), Some("secret"));
    assert_eq!(saved.sslmode, SslMode::Require);
    assert!(dir.join("connections.toml").exists());
    // Connect queues the saved entry.
    state.reduce(Action::ConnConnect);
    assert_eq!(
        state
            .pending_connect_saved
            .as_ref()
            .map(|e| e.name.as_str()),
        Some("app")
    );
    state.pending_connect_saved = None;
    // Delete needs the second press.
    state.reduce(Action::ConnDelete);
    assert_eq!(state.connections.len(), 1);
    state.reduce(Action::ConnDelete);
    assert_eq!(state.connections.len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conn_form_manual_fields_still_work() {
    let mut state = AppState::default();
    state.reduce(Action::ConnNew);
    state.reduce(Action::ConnFormSelect(CONN_NAME));
    state.reduce(Action::ConnFormStartTyping);
    for ch in "dev".chars() {
        state.reduce(Action::ConnFormChar(ch));
    }
    state.reduce(Action::ConnFormStopTyping);
    state.reduce(Action::ConnFormSelect(CONN_USER));
    state.reduce(Action::ConnFormStartTyping);
    for ch in "ada".chars() {
        state.reduce(Action::ConnFormChar(ch));
    }
    state.reduce(Action::ConnFormStopTyping);
    let entry = state.conn_form.as_ref().unwrap().to_saved().unwrap();
    assert_eq!(entry.name, "dev");
    assert_eq!(entry.user, "ada");
    assert_eq!(entry.host, "localhost");
    assert_eq!(entry.dbname, "ada");
}

#[test]
fn conn_form_url_error_keeps_form_and_url_row() {
    let mut state = AppState::default();
    state.reduce(Action::ConnNew);
    state.reduce(Action::ConnFormStartTyping);
    for ch in "postgres://".chars() {
        state.reduce(Action::ConnFormChar(ch));
    }
    state.reduce(Action::ConnFormStopTyping);
    let form = state.conn_form.as_ref().unwrap();
    assert_eq!(form.selected, CONN_URL);
    assert_eq!(form.values[CONN_URL], "postgres://");
    assert!(
        state.status_message.contains("host"),
        "{}",
        state.status_message
    );
}

#[test]
fn conn_form_rejects_bad_port() {
    let mut state = AppState::default();
    state.reduce(Action::ConnNew);
    state.reduce(Action::ConnFormSelect(CONN_PORT));
    state.reduce(Action::ConnFormStartTyping);
    for _ in 0..4 {
        state.reduce(Action::ConnFormBackspace);
    }
    for ch in "abc".chars() {
        state.reduce(Action::ConnFormChar(ch));
    }
    state.reduce(Action::ConnFormStopTyping);
    state.reduce(Action::ConnFormSelect(usize::MAX));
    state.reduce(Action::ConnFormSave);
    assert!(state.conn_form.is_some());
    assert!(
        state.status_message.contains("port"),
        "{}",
        state.status_message
    );
}

#[test]
fn command_conn_add_connect_remove() {
    let dir = std::env::temp_dir().join("pgx_conn_cmd_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = AppState {
        connections_path: Some(dir.join("connections.toml")),
        ..AppState::default()
    };
    let run = |state: &mut AppState, cmd: &str| {
        state.reduce(Action::SetMode(Mode::Command));
        for ch in cmd.chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
    };
    run(
        &mut state,
        "conn add prod postgres://bob@db.internal:5433/app",
    );
    assert_eq!(state.connections.get("prod").map(|e| e.port), Some(5433));
    // URL only: the name is derived from the database.
    run(&mut state, "conn add postgres://eve@db.internal/app2");
    assert_eq!(
        state.connections.get("app2").map(|e| e.user.as_str()),
        Some("eve")
    );
    run(&mut state, "conn connect prod");
    assert_eq!(
        state
            .pending_connect_saved
            .as_ref()
            .map(|e| e.name.as_str()),
        Some("prod")
    );
    run(&mut state, "conn remove prod");
    run(&mut state, "conn remove app2");
    assert!(state.connections.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn double_click_selects_word_under_cursor() {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new("select count from t"),
        ..AppState::default()
    };
    state.reduce(Action::EditorSelectWord(8));
    assert_eq!(state.editor.selection.range(), (7, 12));
}

#[test]
fn double_click_on_separator_keeps_cursor() {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new("a b"),
        ..AppState::default()
    };
    let before = state.editor.selection;
    state.reduce(Action::EditorSelectWord(1));
    assert_eq!(state.editor.selection, before);
}

#[test]
fn snippet_accept_inserts_the_body() {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new(""),
        ..AppState::default()
    };
    let mut snippets = pgx_db::snippets::Snippets::default();
    snippets.snippets.insert(
        "count".into(),
        pgx_db::snippets::Snippet {
            body: "select count(*) from t".into(),
            description: "row count".into(),
        },
    );
    state.snippets = snippets;
    state.reduce(Action::PickerOpenSnippets);
    assert!(state.picker.open);
    state.reduce(Action::PickerAccept);
    assert!(!state.picker.open);
    assert_eq!(state.editor.buffer.text(), "select count(*) from t");
}

#[test]
fn snippet_placeholders_prompt_and_substitute() {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new(""),
        ..AppState::default()
    };
    let mut snippets = pgx_db::snippets::Snippets::default();
    snippets.snippets.insert(
        "lookup".into(),
        pgx_db::snippets::Snippet {
            body: "select * from {schema}.{table} where id = {table}.id".into(),
            description: "lookup".into(),
        },
    );
    state.snippets = snippets;
    state.reduce(Action::PickerOpenSnippets);
    state.reduce(Action::PickerAccept);
    assert_eq!(state.mode, Mode::Command);
    assert_eq!(state.editor.buffer.text(), "");
    assert_eq!(
        state.snippet_prompt.as_ref().map(|p| p.current_name()),
        Some("schema")
    );
    assert!(state.status_message.contains("{schema}"));
    assert!(state.context_hints().contains("Enter next"));

    for ch in "public".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.mode, Mode::Command);
    assert_eq!(state.command, "");
    assert_eq!(
        state.snippet_prompt.as_ref().map(|p| p.current_name()),
        Some("table")
    );
    assert!(state.status_message.contains("{table}"));

    for ch in "users".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.snippet_prompt.is_none());
    assert_eq!(
        state.editor.buffer.text(),
        "select * from public.users where id = users.id"
    );
}

#[test]
fn snippet_placeholder_modal_edits_fields_with_wrap_and_substitutes() {
    let mut state = AppState {
        snippets: pgx_db::snippets::Snippets::default(),
        ..AppState::default()
    };
    state
        .snippets
        .upsert("pair", "select {a}, {b}, {a}", "")
        .unwrap();
    state.picker.set_items(
        vec![pgx_ui::picker::PickerItem {
            label: "pair".into(),
            value: "pair".into(),
            preview: "select {a}, {b}, {a}".into(),
            hint: String::new(),
        }],
        "snippets",
    );
    state.picker.open = true;
    state.picker_mode = PickerMode::Snippets;
    state.reduce(Action::PickerAccept);
    assert_eq!(state.snippet_prompt.as_ref().unwrap().current_name(), "a");
    for ch in "x".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::SnippetPromptMove(true));
    assert_eq!(state.snippet_prompt.as_ref().unwrap().current_name(), "b");
    assert_eq!(state.command, "");
    for ch in "y".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::SnippetPromptMove(true));
    assert_eq!(state.snippet_prompt.as_ref().unwrap().current_name(), "a");
    assert_eq!(state.command, "x");
    state.reduce(Action::SnippetPromptMove(false));
    assert_eq!(state.snippet_prompt.as_ref().unwrap().current_name(), "b");
    assert_eq!(state.command, "y");
    state.reduce(Action::SnippetPromptMove(false));
    assert_eq!(state.snippet_prompt.as_ref().unwrap().current_name(), "a");
    assert_eq!(state.command, "x");
    state.reduce(Action::CommandBackspace);
    for ch in "z".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::SnippetPromptMove(true));
    assert_eq!(state.snippet_prompt.as_ref().unwrap().current_name(), "b");
    assert_eq!(state.command, "y");
    state.reduce(Action::CommandSubmit);
    assert!(state.snippet_prompt.is_none());
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.buffer.text().ends_with("select z, y, z"));
}

#[test]
fn snippet_placeholder_prompt_cancels_without_inserting() {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new(""),
        ..AppState::default()
    };
    let mut snippets = pgx_db::snippets::Snippets::default();
    snippets.snippets.insert(
        "count".into(),
        pgx_db::snippets::Snippet {
            body: "select count(*) from {table}".into(),
            description: "row count".into(),
        },
    );
    state.snippets = snippets;
    state.reduce(Action::PickerOpenSnippets);
    state.reduce(Action::PickerAccept);
    assert_eq!(state.mode, Mode::Command);
    state.reduce(Action::CommandInsert('x'));
    state.reduce(Action::SetMode(Mode::Normal));
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.snippet_prompt.is_none());
    assert!(state.command.is_empty());
    assert_eq!(state.editor.buffer.text(), "");
}

#[test]
fn copy_actions_emit_toasts_and_update_clipboard() {
    let mut state = AppState::default();
    let mut set = pgx_db::result::ResultSet::new("select".into(), std::time::Duration::ZERO);
    set.columns = vec!["a".into(), "b".into()];
    set.rows = vec![vec![Some("1".into()), Some("x".into())]];
    state.results = vec![set];
    state.reduce(Action::GridCopyCell);
    assert_eq!(state.status_message, "cell copied");
    assert_eq!(state.pending_clipboard.as_deref(), Some("1"));
    assert_eq!(state.toasts.text(), Some("cell copied"));
    state.pending_clipboard = None;
    state.reduce(Action::GridCopyRow);
    assert_eq!(state.pending_clipboard.as_deref(), Some("1,x"));
    assert_eq!(state.toasts.text(), Some("row copied"));
    state.pending_clipboard = None;
    state.reduce(Action::GridCopyFormat(pgx_db::export::Format::Csv));
    assert!(
        state
            .toasts
            .text()
            .is_some_and(|text| text.starts_with("copied as"))
    );
    state.pending_clipboard = None;
    state.history.record(pgx_db::history::HistoryEntry {
        sql: "select 1".into(),
        connection: "dev".into(),
        at: 1,
        duration_ms: 1,
        success: true,
        error: None,
        rows: None,
        pinned: false,
    });
    state.reduce(Action::HistoryCopy);
    assert_eq!(state.pending_clipboard.as_deref(), Some("select 1"));
    assert_eq!(state.toasts.text(), Some("copied SQL"));
}

#[test]
fn schema_ddl_invalidates_catalog_and_requests_refresh() {
    let mut state = completion_state("select * from ", vec![table("public", "users")]);
    state.completion.open = true;
    assert!(!state.catalog.is_empty());
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        sql: Some("drop table public.users;".into()),
    }));
    assert!(state.pending_catalog_refresh);
    assert!(state.catalog.is_empty());
    assert!(!state.completion.open);

    let mut state = completion_state("select * from ", vec![table("public", "users")]);
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        sql: Some("select * from public.users".into()),
    }));
    assert!(!state.pending_catalog_refresh);
    assert!(!state.catalog.is_empty());

    let mut state = completion_state("", vec![table("public", "users")]);
    state.reduce(Action::DbEvent(DbEvent::BatchDone {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        vars: Box::new(pgx_db::meta::Vars::default()),
        error: None,
        last_sql: Some("alter table public.users add column x int".into()),
        cancelled: false,
        output_file: None,
    }));
    assert!(state.pending_catalog_refresh);

    let mut state = completion_state("", vec![table("public", "users")]);
    state.reduce(Action::DbEvent(DbEvent::BatchDone {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        vars: Box::new(pgx_db::meta::Vars::default()),
        error: Some("boom".into()),
        last_sql: Some("drop table public.users".into()),
        cancelled: false,
        output_file: None,
    }));
    assert!(!state.pending_catalog_refresh);
}

#[test]
fn history_uses_connection_identity_tag() {
    let mut state = AppState {
        connection_label: "postgres://ada:***@db:5432/app".into(),
        connection_identity: "ada@db:5432/app?sslmode=require".into(),
        ..AppState::default()
    };
    state.pending_history = Some(super::RunRequest {
        sql: "select 1".into(),
        start: 0,
    });
    state.record_history(std::time::Duration::from_millis(2), true, None, Some(1));
    let entry = state.history.entries().last().expect("history entry");
    assert_eq!(entry.connection, "ada@db:5432/app?sslmode=require");
    assert_ne!(entry.connection, state.connection_label);
}

#[test]
fn tree_expand_requests_children_and_shows_them() {
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    state.tree.set_roots(vec![pgx_ui::tree::TreeNode {
        id: "public".into(),
        label: "public".into(),
        leaf: false,
        expanded: false,
        children: Vec::new(),
    }]);
    state.tree.selected = "public".into();
    state.reduce(Action::TreeToggle);
    assert_eq!(state.pending_tree_children.as_deref(), Some("public"));
    let node = pgx_db::catalog::make_node(
        "public.users".into(),
        Some("public".into()),
        pgx_db::catalog::NodeKind::Table,
        "users".into(),
        true,
    );
    state.reduce(Action::DbEvent(DbEvent::CatalogChildren {
        parent_id: "public".into(),
        nodes: vec![node],
    }));
    let visible = state.tree.visible();
    assert!(visible.iter().any(|(id, _)| id == "public.users"));
}

#[test]
fn catalog_loaded_lets_tree_filter_find_unexpanded_columns() {
    use pgx_db::catalog::{NodeKind, make_node};
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    let schema = make_node(
        "fixture".into(),
        None,
        NodeKind::Schema,
        "fixture".into(),
        true,
    );
    state.reduce(Action::DbEvent(DbEvent::CatalogSchemas(vec![
        schema.clone(),
    ])));
    let table = make_node(
        "fixture.users".into(),
        Some("fixture".into()),
        NodeKind::Table,
        "users".into(),
        true,
    );
    let email = make_node(
        "fixture.users.email".into(),
        Some("fixture.users".into()),
        NodeKind::Column,
        "email".into(),
        false,
    );
    state.reduce(Action::DbEvent(DbEvent::CatalogLoaded(vec![
        schema, table, email,
    ])));
    // Bulk-loaded schema already carries children: expanding needs no fetch.
    state.tree.selected = "fixture".into();
    state.reduce(Action::TreeToggle);
    assert!(state.pending_tree_children.is_none());
    assert!(
        state
            .tree
            .visible()
            .iter()
            .any(|(id, _)| id == "fixture.users")
    );
    // Filter reaches unexpanded columns while keeping ancestors.
    state.tree.filter = "email".into();
    let visible = state.tree.visible();
    assert!(visible.iter().any(|(id, _)| id == "fixture.users.email"));
    assert!(visible.iter().any(|(id, _)| id == "fixture.users"));
    assert!(visible.iter().any(|(id, _)| id == "fixture"));
    // Expanding a relation still fetches indexes/constraints/triggers.
    state.tree.filter.clear();
    state.tree.selected = "fixture.users".into();
    state.reduce(Action::TreeToggle);
    assert_eq!(
        state.pending_tree_children.as_deref(),
        Some("fixture.users")
    );
}

#[test]
fn catalog_loaded_refresh_drops_removed_objects() {
    use pgx_db::catalog::{NodeKind, make_node};
    let mut state = AppState::default();
    let schema = make_node(
        "fixture".into(),
        None,
        NodeKind::Schema,
        "fixture".into(),
        true,
    );
    let table = table("fixture", "users");
    let old_column = column("fixture.users", "legacy");
    state.reduce(Action::DbEvent(DbEvent::CatalogLoaded(vec![
        schema.clone(),
        table.clone(),
        old_column,
    ])));
    assert!(state.tree_nodes.contains_key("fixture.users.legacy"));
    assert_eq!(state.catalog.columns_of("fixture.users").len(), 1);
    let new_column = column("fixture.users", "email");
    state.reduce(Action::DbEvent(DbEvent::CatalogLoaded(vec![
        schema, table, new_column,
    ])));
    assert!(!state.tree_nodes.contains_key("fixture.users.legacy"));
    assert!(
        state
            .tree
            .visible()
            .iter()
            .all(|(id, _)| id != "fixture.users.legacy")
    );
    let columns: Vec<String> = state
        .catalog
        .columns_of("fixture.users")
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert_eq!(columns, vec!["email".to_owned()]);
}

#[test]
fn tree_insert_select_rejects_columns() {
    use pgx_db::catalog::{NodeKind, make_node};
    let mut state = AppState::default();
    let column = make_node(
        "public.users.email".into(),
        Some("public.users".into()),
        NodeKind::Column,
        "email".into(),
        false,
    );
    state.tree_nodes.insert(column.id.clone(), column);
    state.tree.selected = "public.users.email".into();
    state.editor = pgx_edit::editor::EditorState::new("select 1;");
    state.reduce(Action::TreeInsertSelect);
    assert_eq!(state.editor.buffer.text(), "select 1;");
    assert!(state.status_message.contains("table or view"));
}

#[test]
fn tree_insert_select_adds_newlines() {
    let mut state = AppState::default();
    state.tree.selected = "public.users".into();
    state.editor = pgx_edit::editor::EditorState::new("select 1;");
    state.reduce(Action::TreeInsertSelect);
    assert_eq!(
        state.editor.buffer.text(),
        "select 1;\nSELECT * FROM \"public\".\"users\" LIMIT 100;\n"
    );
}

#[test]
fn editor_horizontal_scroll_action_clamps() {
    let mut state = AppState {
        term_size: (40, 12),
        editor: pgx_edit::editor::EditorState::new(&"x".repeat(200)),
        ..AppState::default()
    };
    state
        .editor
        .set_selection(pgx_edit::selection::Selection::point(0));
    state.reduce(Action::EditorScrollHorizontal(8));
    assert_eq!(state.editor.left_col, 8);
    state.reduce(Action::EditorScrollHorizontal(-100));
    assert_eq!(state.editor.left_col, 0);
    state.reduce(Action::EditorScrollHorizontal(1000));
    assert!(state.editor.left_col > 100);
}

#[test]
fn tree_horizontal_scroll_action_clamps() {
    let mut state = AppState {
        term_size: (80, 24),
        ..AppState::default()
    };
    state.tree.set_roots(vec![pgx_ui::tree::TreeNode {
        id: "public.very_long_table_name".into(),
        label: "very_long_table_name".into(),
        leaf: true,
        expanded: false,
        children: Vec::new(),
    }]);
    state.reduce(Action::TreeScrollHorizontal(4));
    assert_eq!(state.tree.left, 4);
    state.reduce(Action::TreeScrollHorizontal(-100));
    assert_eq!(state.tree.left, 0);
}

#[test]
fn editor_scrolls_to_keep_cursor_visible() {
    let mut state = AppState {
        term_size: (60, 20),
        editor: pgx_edit::editor::EditorState::new(&"x".repeat(200)),
        ..AppState::default()
    };
    state.reduce(Action::Redraw);
    assert!(state.editor.left_col > 0, "long line should scroll left");
    assert!(state.editor.scroll == 0);

    let mut text = String::new();
    for i in 0..60 {
        text.push_str(&format!("select {i};\n"));
    }
    state.editor = pgx_edit::editor::EditorState::new(&text);
    state.reduce(Action::Redraw);
    assert!(state.editor.scroll > 0, "long buffer should scroll down");

    // Moving back to the top follows the cursor back.
    state
        .editor
        .set_selection(pgx_edit::selection::Selection::point(0));
    state.reduce(Action::Redraw);
    assert_eq!(state.editor.scroll, 0);
    assert_eq!(state.editor.left_col, 0);
}

#[test]
fn dangerous_run_prompts_then_confirms() {
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    state.editor = pgx_edit::editor::EditorState::new("delete from t");
    state.reduce(Action::Run(false));
    assert!(state.pending_confirm.is_some());
    assert!(state.pending_run.is_none());
    state.reduce(Action::RunConfirmed);
    assert!(state.pending_confirm.is_none());
    assert!(state.pending_run.is_some());
}

#[test]
fn repeated_run_confirms_pending_dangerous_statement() {
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    state.editor = pgx_edit::editor::EditorState::new("delete from t");
    state.reduce(Action::Run(false));
    assert!(state.pending_confirm.is_some());
    assert!(state.pending_run.is_none());
    state.reduce(Action::Run(false));
    assert!(state.pending_confirm.is_none());
    assert!(state.pending_run.is_some());

    // Editing to a different dangerous statement still re-prompts.
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    state.editor = pgx_edit::editor::EditorState::new("delete from t");
    state.reduce(Action::Run(false));
    state.editor = pgx_edit::editor::EditorState::new("drop table u");
    state.reduce(Action::Run(false));
    assert!(state.pending_confirm.is_some());
    assert!(state.pending_run.is_none());
}

#[test]
fn stale_confirm_does_not_run_old_sql() {
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    state.editor = pgx_edit::editor::EditorState::new("delete from t");
    state.reduce(Action::Run(false));
    assert!(state.pending_confirm.is_some());

    // Buffer edited to a safe statement: confirm runs the new statement.
    state.editor = pgx_edit::editor::EditorState::new("select 1");
    state.reduce(Action::RunConfirmed);
    assert_eq!(
        state.pending_run.expect("new sql runs").sql.trim(),
        "select 1"
    );

    // Buffer edited to another dangerous statement: prompts again.
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    state.editor = pgx_edit::editor::EditorState::new("delete from t");
    state.reduce(Action::Run(false));
    state.editor = pgx_edit::editor::EditorState::new("drop table t");
    state.reduce(Action::RunConfirmed);
    assert!(state.pending_run.is_none());
    assert!(state.pending_confirm.is_some());
}

#[test]
fn quit_warns_once_with_open_transaction() {
    let mut state = AppState {
        txn: "in transaction".into(),
        ..AppState::default()
    };
    state.reduce(Action::Quit);
    assert!(!state.quit);
    assert!(state.quit_pending);
    assert!(state.status_message.contains("open transaction"));
    state.reduce(Action::Quit);
    assert!(state.quit);
}

#[test]
fn quit_is_immediate_when_idle() {
    let mut state = AppState::default();
    state.reduce(Action::Quit);
    assert!(state.quit);
}

#[test]
fn edit_request_and_replace_buffer_update_editor() {
    let mut state = AppState {
        running: true,
        ..AppState::default()
    };
    state.reduce(Action::DbEvent(DbEvent::EditRequest {
        text: "select 1;\n".into(),
    }));
    assert!(!state.running);
    assert_eq!(state.pending_edit.as_deref(), Some("select 1;\n"));
    state.pending_edit = None;
    state.reduce(Action::ReplaceBuffer("select 99;\n".into()));
    assert_eq!(state.editor.buffer.text(), "select 99;\n");
    assert_eq!(state.status_message, "buffer edited");
}

#[test]
fn batch_done_applies_pset_options_and_output_file() {
    let mut vars = pgx_db::meta::Vars::default();
    vars.set_pset("null", Some("∅")).expect("pset null");
    vars.set_pset("border", Some("2")).expect("pset border");
    let mut state = AppState::default();
    state.reduce(Action::DbEvent(DbEvent::BatchDone {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        vars: Box::new(vars),
        error: None,
        last_sql: None,
        cancelled: false,
        output_file: Some("/tmp/pgx-out.csv".into()),
    }));
    assert_eq!(state.grid.null_text, "∅");
    assert_eq!(state.grid.border, 2);
    assert_eq!(
        state.output_file.as_deref(),
        Some(std::path::Path::new("/tmp/pgx-out.csv"))
    );
}

#[test]
fn result_navigation_cycles_active_sets() {
    let mut first = pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
    first.columns = vec!["a".into()];
    first.rows = vec![vec![Some("one".into())]];
    let mut second = pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
    second.columns = vec!["b".into()];
    second.rows = vec![vec![Some("two".into())]];
    let mut state = AppState {
        results: vec![first, second],
        grid: pgx_ui::results::GridState {
            row: 0,
            col: 0,
            top: 0,
            ..pgx_ui::results::GridState::default()
        },
        ..AppState::default()
    };
    assert_eq!(state.active_set().map(|s| s.columns[0].as_str()), Some("a"));
    state.reduce(Action::ResultMove(1));
    assert_eq!(state.result_index, 1);
    assert_eq!(state.status_message, "result 2/2");
    assert_eq!(state.active_set().map(|s| s.columns[0].as_str()), Some("b"));
    state.reduce(Action::ResultMove(1));
    assert_eq!(state.result_index, 0);
    assert_eq!(state.status_message, "result 1/2");
}

#[test]
fn grid_copy_row_handles_empty_result_without_panicking() {
    let mut empty = pgx_db::result::ResultSet::new("SELECT".into(), std::time::Duration::ZERO);
    empty.columns = vec!["a".into()];
    let mut state = AppState {
        results: vec![empty],
        ..AppState::default()
    };
    state.reduce(Action::GridCopyRow);
    assert_eq!(state.status_message, "no row to copy");
    assert!(state.pending_clipboard.is_none());
}

#[test]
fn db_events_normalize_txn_labels() {
    let mut state = AppState::default();
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "InTransaction".into(),
        sql: None,
    }));
    assert_eq!(state.txn, "in transaction");
    state.reduce(Action::DbEvent(DbEvent::Error {
        message: "boom".into(),
        position: None,
        buffer_start: 0,
        txn: "Failed".into(),
    }));
    assert_eq!(state.txn, "failed");
}

#[test]
fn tab_create_focuses_editor() {
    let mut state = AppState {
        focus: Pane::Results,
        ..AppState::default()
    };
    state.reduce(Action::TabCreate);
    assert_eq!(state.focus, Pane::Editor);
}

#[test]
fn resize_is_clamped() {
    let mut state = AppState::default();
    state.reduce(Action::ResizeTree(5.0));
    state.reduce(Action::ResizeEditor(-1.0));
    assert_eq!(state.layout.tree_width, 0.45);
    assert_eq!(state.layout.editor_height, 0.25);
}

/// Build a state with the editor text set and a catalog loaded from
/// the given nodes, then return it with completion refreshed at the end.
fn completion_state(text: &str, nodes: Vec<pgx_db::catalog::CatalogNode>) -> AppState {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new(text),
        ..AppState::default()
    };
    let head = state.editor.buffer.len_chars();
    state
        .editor
        .set_selection(pgx_edit::selection::Selection::point(head));
    state.tree_nodes = nodes
        .iter()
        .cloned()
        .map(|node| (node.id.clone(), node))
        .collect();
    state.rebuild_completion_snapshot();
    state.refresh_completion();
    state
}

fn table(schema: &str, name: &str) -> pgx_db::catalog::CatalogNode {
    pgx_db::catalog::make_node(
        format!("{schema}.{name}"),
        Some(schema.into()),
        pgx_db::catalog::NodeKind::Table,
        name.into(),
        true,
    )
}

fn column(relation: &str, name: &str) -> pgx_db::catalog::CatalogNode {
    pgx_db::catalog::make_node(
        format!("{relation}.{name}"),
        Some(relation.into()),
        pgx_db::catalog::NodeKind::Column,
        name.into(),
        false,
    )
}

fn labels(state: &AppState) -> Vec<String> {
    state
        .completion
        .candidates
        .iter()
        .map(|c| c.label.clone())
        .collect()
}

// The 30 documented completion scenarios (M7 acceptance criteria).

#[test]
fn scenario_01_empty_context_offers_keywords_and_catalog() {
    let state = completion_state("select ", vec![table("public", "users")]);
    assert!(labels(&state).contains(&"SELECT".to_owned()));
    assert!(labels(&state).contains(&"users".to_owned()));
}

#[test]
fn scenario_02_keyword_prefix_filters() {
    let mut state = completion_state("select ", vec![]);
    state.completion.rank("sel");
    assert!(labels(&state).contains(&"SELECT".to_owned()));
}

#[test]
fn scenario_03_after_from_lists_tables() {
    let state = completion_state(
        "select * from ",
        vec![table("public", "users"), table("public", "orders")],
    );
    let labels = labels(&state);
    assert!(labels.contains(&"users".to_owned()));
    assert!(labels.contains(&"orders".to_owned()));
}

#[test]
fn scenario_04_after_join_lists_tables() {
    let state = completion_state("select * from a join ", vec![table("public", "users")]);
    assert!(labels(&state).contains(&"users".to_owned()));
}

#[test]
fn scenario_05_after_from_uppercase_keyword() {
    let state = completion_state("SELECT * FROM ", vec![table("public", "users")]);
    assert!(labels(&state).contains(&"users".to_owned()));
}

#[test]
fn scenario_06_schema_dot_lists_schema_relations() {
    let state = completion_state(
        "select * from public.",
        vec![table("public", "users"), table("public", "orders")],
    );
    let labels = labels(&state);
    assert!(labels.contains(&"users".to_owned()));
    assert!(!labels.contains(&"SELECT".to_owned()));
}

#[test]
fn scenario_07_schema_dot_filters_by_prefix() {
    let mut state = completion_state(
        "select * from public.",
        vec![table("public", "users"), table("public", "orders")],
    );
    // Simulate typing: cursor after `us`.
    state.editor = pgx_edit::editor::EditorState::new("select * from public.us");
    let head = state.editor.buffer.len_chars();
    state
        .editor
        .set_selection(pgx_edit::selection::Selection::point(head));
    state.refresh_completion();
    let labels = labels(&state);
    assert!(labels.contains(&"users".to_owned()));
    assert!(!labels.contains(&"orders".to_owned()));
}

#[test]
fn scenario_08_alias_dot_lists_columns() {
    let state = completion_state(
        "select u. from users u; ",
        vec![column("users", "id"), column("users", "name")],
    );
    let labels = labels(&state);
    assert!(
        labels.contains(&"id".to_owned()) || labels.contains(&"name".to_owned()),
        "expected columns from alias u, got {labels:?}"
    );
}

#[test]
fn scenario_09_alias_as_dot_lists_columns() {
    let state = completion_state(
        "select usr. from users as usr; ",
        vec![column("users", "id")],
    );
    assert!(labels(&state).contains(&"id".to_owned()));
}

#[test]
fn scenario_10_unknown_alias_offers_nothing_specific() {
    let state = completion_state("select zzz. from users", vec![]);
    // Unknown alias and no catalog: schema_items empty.
    assert!(labels(&state).is_empty());
}

#[test]
fn scenario_11_mid_word_is_general() {
    let state = completion_state("sel", vec![]);
    assert!(labels(&state).contains(&"SELECT".to_owned()));
}

#[test]
fn scenario_12_after_semicolon_is_general() {
    let state = completion_state("select 1;\n", vec![table("public", "users")]);
    let labels = labels(&state);
    assert!(labels.contains(&"users".to_owned()));
}

#[test]
fn scenario_13_after_semicolon_from_is_relation() {
    let state = completion_state("select 1;\nselect * from ", vec![table("public", "users")]);
    assert!(labels(&state).contains(&"users".to_owned()));
}

#[test]
fn scenario_14_empty_catalog_still_offers_keywords() {
    let state = completion_state("select ", vec![]);
    assert!(!labels(&state).is_empty());
}

#[test]
fn scenario_15_views_in_from_context() {
    let view = pgx_db::catalog::make_node(
        "public.v".into(),
        Some("public".into()),
        pgx_db::catalog::NodeKind::View,
        "v".into(),
        false,
    );
    let state = completion_state("select * from ", vec![view]);
    assert!(labels(&state).contains(&"v".to_owned()));
}

#[test]
fn scenario_16_columns_not_offered_after_from() {
    let state = completion_state("select * from ", vec![column("public.users", "id")]);
    assert!(!labels(&state).contains(&"id".to_owned()));
}

#[test]
fn scenario_17_function_items_in_general() {
    let func = pgx_db::catalog::make_node(
        "public.count_rows".into(),
        Some("public".into()),
        pgx_db::catalog::NodeKind::Function,
        "count_rows".into(),
        false,
    );
    let state = completion_state("select ", vec![func]);
    assert!(labels(&state).contains(&"count_rows".to_owned()));
}

#[test]
fn scenario_18_accept_replaces_prefix() {
    let mut state = completion_state("select sel", vec![]);
    state.completion.rank("sel");
    if let Some(label) = state.completion.selected_label().map(str::to_owned) {
        state.accept_completion(&label);
    }
    state.completion.close();
    let text = state.editor.buffer.text();
    assert!(text.starts_with("select "), "got {text:?}");
}

#[test]
fn scenario_19_open_state_matches_candidates() {
    let state = completion_state("select 1; -- done\n", vec![]);
    assert_eq!(
        state.completion.open,
        !state.completion.candidates.is_empty()
    );
}

#[test]
fn scenario_20_schema_qualified_alias_dot() {
    let state = completion_state(
        "select o. from public.orders o; ",
        vec![column("public.orders", "id")],
    );
    let labels = labels(&state);
    assert!(labels.contains(&"id".to_owned()), "got {labels:?}");
}

#[test]
fn scenario_20b_alias_dot_resolves_unqualified_relation_through_catalog() {
    let nodes = vec![
        table("public", "orders"),
        column("public.orders", "id"),
        column("public.orders", "total"),
    ];
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new("select o. from orders o; "),
        ..AppState::default()
    };
    let head = "select o.".chars().count();
    state
        .editor
        .set_selection(pgx_edit::selection::Selection::point(head));
    state.tree_nodes = nodes
        .into_iter()
        .map(|node| (node.id.clone(), node))
        .collect();
    state.rebuild_completion_snapshot();
    state.refresh_completion();
    let labels = labels(&state);
    assert!(labels.contains(&"id".to_owned()), "got {labels:?}");
    assert!(labels.contains(&"total".to_owned()), "got {labels:?}");
}

#[test]
fn scenario_21_two_joins_last_alias_wins() {
    let state = completion_state(
        "select o. from users u join orders o on true; ",
        vec![
            column("public.users", "id"),
            column("public.orders", "total"),
        ],
    );
    let labels = labels(&state);
    assert!(labels.contains(&"total".to_owned()), "got {labels:?}");
}

#[test]
fn scenario_22_cursor_mid_buffer_uses_text_before_cursor() {
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new("select * from \nselect 2"),
        ..AppState::default()
    };
    let head = "select * from ".chars().count();
    state
        .editor
        .set_selection(pgx_edit::selection::Selection::point(head));
    state.rebuild_completion_snapshot();
    state.refresh_completion();
    // Empty catalog: no relation candidates; must not panic.
    assert!(labels(&state).is_empty());
}

#[test]
fn scenario_23_ranking_prefers_exact_prefix() {
    let mut state = completion_state("select ", vec![]);
    state.completion.set_pool(vec![
        pgx_ui::completion::Candidate {
            label: "zzz_select".into(),
            detail: String::new(),
        },
        pgx_ui::completion::Candidate {
            label: "select".into(),
            detail: String::new(),
        },
    ]);
    state.completion.rank("select");
    assert_eq!(state.completion.candidates[0].label, "select");
}

#[test]
fn scenario_24_no_match_empties_list() {
    let mut state = completion_state("select ", vec![]);
    state.completion.rank("qqqqzzz");
    assert!(state.completion.candidates.is_empty());
}

#[test]
fn scenario_25_selection_moves_within_bounds() {
    let mut state = completion_state("select ", vec![]);
    if state.completion.candidates.is_empty() {
        return;
    }
    state.completion.move_selection(true);
    assert!(state.completion.selected < state.completion.candidates.len());
    for _ in 0..(state.completion.candidates.len() + 10) {
        state.completion.move_selection(true);
    }
    assert_eq!(
        state.completion.selected,
        state.completion.candidates.len() - 1
    );
}

#[test]
fn scenario_26_detail_suffix_shows_kind() {
    let state = completion_state("select * from ", vec![table("public", "users")]);
    let detail = state
        .completion
        .candidates
        .iter()
        .find(|c| c.label == "users")
        .map(|c| c.detail.clone());
    assert_eq!(detail.as_deref(), Some("table"));
}

#[test]
fn scenario_27_ranking_is_case_insensitive() {
    let mut state = completion_state("select ", vec![]);
    state.completion.rank("seLe");
    assert!(
        labels(&state)
            .iter()
            .any(|l| l.eq_ignore_ascii_case("select"))
    );
}

#[test]
fn scenario_28_trailing_dot_only_no_prefix() {
    let state = completion_state("select public.", vec![table("public", "users")]);
    assert_eq!(state.completion.prefix, "");
    assert!(labels(&state).contains(&"users".to_owned()));
}

#[test]
fn scenario_29_string_literal_does_not_panic() {
    let state = completion_state("select 'from users' ", vec![table("public", "users")]);
    assert_eq!(state.editor.buffer.text(), "select 'from users' ");
    assert_eq!(
        state.editor.selection.head(),
        state.editor.buffer.len_chars()
    );
}

#[test]
fn insert_shortcuts_edit_words_lines_and_clear() {
    use pgx_edit::keymap::Key;
    use pgx_edit::selection::Selection;
    let mut state = AppState::default();
    state.editor.set_mode(pgx_edit::mode::Mode::Insert);
    state.editor.set_text("select alpha beta");
    state.reduce(Action::EditorKey(Key::CtrlBackspace));
    assert_eq!(state.editor.buffer.text(), "select alpha ");
    state.editor.set_text("one two three");
    state.editor.set_selection(Selection::point(4));
    state.reduce(Action::EditorKey(Key::CtrlDelete));
    assert_eq!(state.editor.buffer.text(), "one three");
    state.editor.set_text("one\ntwo\nthree");
    state.reduce(Action::EditorKey(Key::Ctrl('k')));
    assert_eq!(state.editor.buffer.text(), "one\ntwo");
    state.reduce(Action::EditorKey(Key::Ctrl('l')));
    assert!(state.editor.buffer.is_empty());
    assert_eq!(state.editor.mode, pgx_edit::mode::Mode::Insert);
}

#[test]
fn typing_in_insert_mode_opens_completion_popup() {
    use pgx_edit::keymap::Key;
    let mut state = completion_state(
        "select * from ",
        vec![table("public", "users"), column("public.users", "user_id")],
    );
    state.editor.set_mode(pgx_edit::mode::Mode::Insert);
    state.completion.close();
    state.reduce(Action::EditorKey(Key::Char('u')));
    assert!(state.completion.open, "typing should open completion");
    assert_eq!(state.completion.prefix, "u");
    assert!(labels(&state).contains(&"users".to_owned()));
    // After FROM only relations are offered, not keywords or columns.
    assert!(!labels(&state).contains(&"USER".to_owned()));
    assert!(!labels(&state).contains(&"user_id".to_owned()));
    state.reduce(Action::EditorKey(Key::Char('s')));
    assert!(state.completion.open);
    assert_eq!(state.completion.prefix, "us");
    assert!(labels(&state).contains(&"users".to_owned()));
    // Space leaves the identifier and closes the popup.
    state.reduce(Action::EditorKey(Key::Char(' ')));
    assert!(!state.completion.open);
    // Typing again reopens it, and one Esc closes it and exits Insert.
    state.reduce(Action::EditorKey(Key::Char('x')));
    assert!(state.completion.open);
    state.reduce(Action::EditorKey(Key::Esc));
    assert!(!state.completion.open);
    assert_eq!(state.editor.mode, pgx_edit::mode::Mode::Normal);
}

#[test]
fn typing_dot_opens_schema_completion_and_paste_does_not() {
    use pgx_edit::keymap::Key;
    let mut state = completion_state(
        "select * from ",
        vec![table("public", "users"), table("public", "orders")],
    );
    state.editor.set_mode(pgx_edit::mode::Mode::Insert);
    state.completion.close();
    for ch in "public.".chars() {
        state.reduce(Action::EditorKey(Key::Char(ch)));
    }
    assert!(state.completion.open);
    assert!(labels(&state).contains(&"users".to_owned()));
    // Bracketed paste is a single edit and must not open a popup.
    state.editor.set_mode(pgx_edit::mode::Mode::Insert);
    state.completion.close();
    state.reduce(Action::EditorCommand(
        pgx_edit::command::Command::InsertText("use".into()),
    ));
    assert!(!state.completion.open);
}

#[test]
fn scenario_30_empty_buffer_is_general() {
    let state = completion_state("", vec![table("public", "users")]);
    assert!(labels(&state).contains(&"SELECT".to_owned()));
}

fn run_command(state: &mut AppState, command: &str) {
    state.reduce(Action::SetMode(Mode::Command));
    for ch in command.chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
}

#[test]
fn startup_picker_selects_last_and_queues_saved_connection() {
    use pgx_db::connections::SavedConnection;
    let mut state = AppState::default();
    state.connections.upsert(
        SavedConnection::new(
            "dev",
            "localhost",
            5432,
            "dev",
            None,
            "devdb",
            SslMode::Prefer,
        )
        .unwrap(),
    );
    state.connections.upsert(
        SavedConnection::new(
            "prod",
            "db.internal",
            5432,
            "app",
            None,
            "prod",
            SslMode::Require,
        )
        .unwrap(),
    );
    state.last_connection = Some("dev".into());
    state.reduce(Action::PickerOpenStartup);
    assert!(state.picker.open);
    assert_eq!(state.picker_mode, PickerMode::Connections);
    let selected = state.picker.selected_item().expect("selection");
    assert_eq!(selected.value, "dev");
    assert!(selected.label.contains('★'));
    state.reduce(Action::PickerAccept);
    assert!(!state.picker.open);
    assert_eq!(
        state
            .pending_connect_saved
            .as_ref()
            .map(|e| e.name.as_str()),
        Some("dev")
    );
    assert_eq!(state.last_connection.as_deref(), Some("dev"));
}

#[test]
fn editor_search_regex_count_replace_and_toggles() {
    use pgx_edit::keymap::Key;
    let mut state = AppState {
        editor: pgx_edit::editor::EditorState::new("foo bar FOO baz"),
        ..AppState::default()
    };
    state.editor.set_mode(pgx_edit::mode::Mode::Normal);
    state.reduce(Action::EditorKey(Key::Char('/')));
    assert!(state.editor_searching);
    state.reduce(Action::EditorKey(Key::Ctrl('r')));
    assert!(state.editor_search_regex);
    for ch in "f.o".chars() {
        state.reduce(Action::EditorKey(Key::Char(ch)));
    }
    assert!(
        state.status_message.contains("2 matches"),
        "{}",
        state.status_message
    );
    assert!(state.status_message.contains("regex"));
    // Search finds the first match.
    state.reduce(Action::EditorKey(Key::Enter));
    assert!(!state.editor_searching);
    assert_eq!(state.editor.selection.range(), (0, 3));
    // Replace prompt: pattern then Tab replacement, Enter apply.
    state.reduce(Action::EditorKey(Key::Char('/')));
    state.reduce(Action::EditorKey(Key::Ctrl('r')));
    for ch in "f.o".chars() {
        state.reduce(Action::EditorKey(Key::Char(ch)));
    }
    state.reduce(Action::EditorKey(Key::Tab));
    assert!(state.editor_search_replacing);
    state.reduce(Action::EditorKey(Key::Char('X')));
    state.reduce(Action::EditorKey(Key::Enter));
    assert_eq!(state.editor.buffer.text(), "X bar X baz");
    assert!(state.status_message.contains("replaced 2 matches"));
    // Command API honors regex toggle and can format.
    state.editor.set_mode(pgx_edit::mode::Mode::Normal);
    run_command(&mut state, "replace X Y");
    assert_eq!(state.editor.buffer.text(), "Y bar Y baz");
    run_command(&mut state, "set regex off");
    run_command(&mut state, "replace Y Z");
    assert_eq!(state.editor.buffer.text(), "Z bar Z baz");
}

#[test]
fn editor_format_whitespace_wrap_and_file_commands() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-editor-files-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.sql");
    std::fs::write(&init, "select id, name from users where active = true;\n").unwrap();
    let mut state = AppState {
        connected: true,
        editor: pgx_edit::editor::EditorState::new(""),
        ..AppState::default()
    };
    run_command(&mut state, &format!("open {}", init.display()));
    assert_eq!(
        state.editor.buffer.text(),
        "select id, name from users where active = true;\n"
    );
    assert_eq!(
        state.tabs.active_tab().map(|t| t.name.as_str()),
        Some("init.sql")
    );
    let canonical = std::fs::canonicalize(&init)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        state.recent_files.first().map(String::as_str),
        Some(canonical.as_str())
    );
    run_command(&mut state, "open");
    assert_eq!(state.picker_mode, PickerMode::RecentFiles);
    assert!(state.picker.open);
    state.reduce(Action::PickerCancel);
    run_command(&mut state, "recent");
    assert_eq!(state.picker_mode, PickerMode::RecentFiles);
    state.reduce(Action::PickerCancel);
    run_command(&mut state, "rename init");
    assert_eq!(
        state.tabs.active_tab().map(|t| t.name.as_str()),
        Some("init")
    );
    run_command(&mut state, "format");
    assert_eq!(
        state.editor.buffer.text(),
        "SELECT id, name\nFROM users\nWHERE active = true;\n"
    );
    let out = dir.join("out.sql");
    run_command(&mut state, &format!("write {}", out.display()));
    assert!(out.exists());
    run_command(&mut state, "set ws on");
    assert!(state.editor.show_whitespace);
    run_command(&mut state, "set wrap on");
    assert!(state.editor.wrap);
    // runfile opens and queues the whole buffer for execution.
    let run = dir.join("runme.sql");
    std::fs::write(&run, "select 42;\n").unwrap();
    run_command(&mut state, &format!("runfile {}", run.display()));
    assert_eq!(state.editor.buffer.text(), "select 42;\n");
    assert_eq!(
        state.pending_run.as_ref().map(|r| r.sql.as_str()),
        Some("select 42;\n")
    );
    assert!(state.running);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn grid_column_picker_hides_and_widths_persist() {
    let mut state = AppState {
        results: vec![{
            let mut set =
                pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
            set.columns = vec!["id".into(), "name".into(), "spare".into()];
            set.rows = vec![vec![Some("1".into()), Some("Ada".into()), None]];
            set
        }],
        result_sql: Some("select id, name, spare from public.users".into()),
        ..AppState::default()
    };
    state.grid.ensure_widths(3);
    state.reduce(Action::PickerOpenColumns);
    assert_eq!(state.picker_mode, PickerMode::Columns);
    assert!(state.picker.items[0].label.starts_with("[x]"));
    state.picker.selected = 1;
    state.reduce(Action::PickerAccept);
    assert!(state.grid.hidden_columns.contains(&1));
    assert_eq!(state.picker_mode, PickerMode::Columns, "picker stays open");
    state.reduce(Action::PickerCancel);
    assert!(!state.picker.open);

    state.reduce(Action::GridResize { col: 0, delta: 4 });
    let key = super::column_width_key("select id, name, spare from public.users");
    let saved = state.column_widths.get(&key).cloned().unwrap();
    assert_eq!(saved[0], state.grid.widths[0]);
    // New results for the same query restore saved widths.
    let widths = state.grid.widths.clone();
    state.grid.widths.clear();
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![{
            let mut set =
                pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
            set.columns = vec!["id".into(), "name".into(), "spare".into()];
            set.rows = Vec::new();
            set
        }],
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        sql: Some("select id, name, spare from public.users".into()),
    }));
    assert_eq!(state.grid.widths, widths);
}

#[test]
fn help_tabs_export_and_theme_gallery_preview() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-help-export-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = AppState::default();
    state.reduce(Action::HelpOpen);
    state.reduce(Action::HelpTab(pgx_ui::help::HelpTab::Commands));
    assert_eq!(state.help_tab, pgx_ui::help::HelpTab::Commands);
    state.reduce(Action::HelpNextTab(false));
    assert_eq!(state.help_tab, pgx_ui::help::HelpTab::Schema);
    state.reduce(Action::HelpNextTab(true));
    assert_eq!(state.help_tab, pgx_ui::help::HelpTab::Commands);
    let path = dir.join("help.md");
    run_command(&mut state, &format!("help export {}", path.display()));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("## Keys"), "{text}");
    assert!(text.contains("## Commands"), "{text}");
    assert!(text.contains(":runfile"), "{text}:runfile");
    // Theme gallery previews on move and restores on Esc.
    state.reduce(Action::PickerOpenThemes);
    assert_eq!(state.theme_name, "vscode");
    state.reduce(Action::PickerMove(true));
    assert_eq!(state.theme_name, "petrol");
    state.reduce(Action::PickerCancel);
    assert_eq!(state.theme_name, "vscode");
    state.reduce(Action::PickerOpenThemes);
    state.reduce(Action::PickerMove(true));
    state.reduce(Action::PickerAccept);
    assert_eq!(state.theme_name, "petrol");
    assert!(state.theme_preview_original.is_none());
    // Palette editor and theme import persist a custom theme.
    run_command(&mut state, "theme edit accent #123456");
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.accent, "#123456");
    assert!(state.custom_theme.is_some());
    state.reduce(Action::PickerOpenThemes);
    assert!(state.picker.items.iter().any(|item| item.value == "custom"));
    state.reduce(Action::PickerCancel);
    let theme_path = dir.join("custom-theme.toml");
    std::fs::write(&theme_path, "accent = \"#abcdef\"\n").unwrap();
    run_command(
        &mut state,
        &format!("theme import {}", theme_path.display()),
    );
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.accent, "#abcdef");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plans_history_compare_and_lineage() {
    let mut state = AppState {
        connected: true,
        ..AppState::default()
    };
    let plan_result = |text: &str| {
        let mut set = pgx_db::result::ResultSet::new("EXPLAIN".into(), std::time::Duration::ZERO);
        set.columns = vec!["QUERY PLAN".into()];
        set.rows = text
            .lines()
            .map(|line| vec![Some(line.to_owned())])
            .collect();
        vec![set]
    };
    state.reduce(Action::DbEvent(DbEvent::Results {
            sets: plan_result(
                "Seq Scan on users  (cost=0.00..1.00 rows=1 width=4) (actual time=0.01..0.02 rows=1 loops=1)\nPlanning Time: 0.1 ms",
            ),
            elapsed: std::time::Duration::from_millis(1),
            txn: "Idle".into(),
            sql: Some("EXPLAIN (ANALYZE) SELECT * FROM users".into()),
        }));
    state.reduce(Action::DbEvent(DbEvent::Results {
            sets: plan_result(
                "Index Scan using users_pkey on users  (cost=0.15..8.17 rows=1 width=4) (actual time=0.02..0.03 rows=1 loops=1)\nPlanning Time: 0.2 ms",
            ),
            elapsed: std::time::Duration::from_millis(1),
            txn: "Idle".into(),
            sql: Some("EXPLAIN (ANALYZE) SELECT * FROM users WHERE id = 1".into()),
        }));
    assert_eq!(state.saved_plans.len(), 2);
    state.reduce(Action::ComparePlans);
    assert!(state.pager.open);
    let text = state.pager.text.clone();
    assert!(text.contains("EXPLAIN comparison"), "{text}");
    assert!(text.contains("+ "), "{text}");
    assert!(text.contains("- "), "{text}");
    state.reduce(Action::PagerClose);
    state.reduce(Action::PickerOpenPlans);
    assert_eq!(state.picker_mode, PickerMode::Plans);
    assert_eq!(state.picker.items.len(), 2);
    state.reduce(Action::PickerAccept);
    assert!(state.results[0].columns[0] == "QUERY PLAN");
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: plan_result("Seq Scan on users"),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        sql: Some("EXPLAIN SELECT * FROM users WHERE name = 'Ada'".into()),
    }));
    state.reduce(Action::ShowLineage);
    assert!(state.pager.open);
    let lineage = state.pager.text.clone();
    assert!(lineage.contains("users"), "{lineage}");
    assert!(lineage.contains("name"), "{lineage}");
}

#[test]
fn pinned_results_browse_and_compare() {
    let mut state = AppState {
        results: vec![{
            let mut set =
                pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
            set.columns = vec!["id".into(), "name".into()];
            set.rows = vec![
                vec![Some("1".into()), Some("Ada".into())],
                vec![Some("2".into()), Some("Grace".into())],
            ];
            set
        }],
        result_sql: Some("select id, name from users".into()),
        ..AppState::default()
    };
    state.reduce(Action::GridPinResult);
    assert_eq!(state.pinned_results.len(), 1);
    assert_eq!(state.toasts.text(), Some("result pinned"));
    state.results[0].rows.pop();
    state.results[0].rows[0][1] = Some("Changed".into());
    run_command(&mut state, "compare");
    assert!(state.pager.open);
    let text = state.pager.text.clone();
    assert!(text.contains("pinned:"), "{text}");
    assert!(text.contains("Ada"), "{text}");
    assert!(text.contains("Changed"), "{text}");
    state.reduce(Action::PagerClose);
    state.reduce(Action::PickerOpenPinned);
    assert_eq!(state.picker_mode, PickerMode::PinnedResults);
    state.reduce(Action::PickerAccept);
    assert_eq!(state.results[0].rows.len(), 2);
    assert_eq!(state.results[0].rows[0][1].as_deref(), Some("Ada"));
}

#[test]
fn inline_edit_stage_rollback_delete_insert_and_commit() {
    let mut state = AppState {
        connected: true,
        results: vec![{
            let mut set =
                pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
            set.columns = vec!["id".into(), "name".into()];
            set.rows = vec![
                vec![Some("1".into()), Some("Ada".into())],
                vec![Some("2".into()), Some("Grace".into())],
            ];
            set
        }],
        result_sql: Some("select id, name from public.users".into()),
        ..AppState::default()
    };
    state.grid.ensure_widths(2);
    state.grid.col = 1;
    state.reduce(Action::DataEditCell);
    assert_eq!(state.mode, Mode::Command);
    assert!(state.data_edit_prompt.is_some());
    for ch in "Ada2".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.data_edits.len(), 1);
    assert_eq!(
        state.data_edits[0].sql,
        "UPDATE \"public\".\"users\" SET \"name\" = 'Ada2' WHERE \"id\" = '1'"
    );
    assert_eq!(state.results[0].rows[0][1].as_deref(), Some("Ada2"));
    // Empty input stages NULL.
    state.reduce(Action::DataEditCell);
    state.reduce(Action::CommandSubmit);
    assert_eq!(state.results[0].rows[0][1], None);
    assert!(state.data_edits[1].sql.contains("SET \"name\" = NULL"));
    // Rollback restores both edits.
    state.reduce(Action::DataEditRollback);
    assert!(state.data_edits.is_empty());
    assert_eq!(state.results[0].rows[0][1].as_deref(), Some("Ada"));

    // Delete row and rollback restores it.
    state.grid.row = 1;
    state.reduce(Action::DataDeleteRow);
    assert_eq!(state.results[0].rows.len(), 1);
    assert!(
        state.data_edits[0]
            .sql
            .starts_with("DELETE FROM \"public\".\"users\"")
    );
    state.reduce(Action::DataEditRollback);
    assert_eq!(state.results[0].rows.len(), 2);

    // Insert row command stages SQL; commit queues a transaction.
    run_command(&mut state, "insert-row id=3 name=Linus");
    assert_eq!(state.data_edits.len(), 1);
    assert!(
        state.data_edits[0]
            .sql
            .contains("INSERT INTO \"public\".\"users\"")
    );
    state.grid.row = 0;
    state.grid.col = 1;
    state.reduce(Action::DataEditCell);
    for ch in "Ada3".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    state.reduce(Action::DataEditCommit);
    let run = state.pending_run.as_ref().expect("commit queued");
    assert!(run.sql.starts_with("BEGIN;\n"), "{}", run.sql);
    assert!(run.sql.contains("INSERT INTO"), "{}", run.sql);
    assert!(run.sql.ends_with("COMMIT;"), "{}", run.sql);
    assert!(state.data_edit_commit_running);
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: Vec::new(),
        elapsed: std::time::Duration::ZERO,
        txn: "Idle".into(),
        sql: None,
    }));
    assert!(state.data_edits.is_empty());
    assert!(!state.data_edit_commit_running);
    assert!(state.status_message.contains("edits committed"));

    // Read-only refuses edits.
    state.read_only = true;
    state.reduce(Action::DataEditCell);
    assert!(state.data_edit_prompt.is_none());
    assert!(state.status_message.contains("read-only"));
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn export_dialog_and_recent_directories() {
    let dir = std::env::temp_dir().join(format!("pgx-export-dialog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = AppState::default();
    let mut set = ResultSet::new("select id".into(), std::time::Duration::ZERO);
    set.columns = vec!["id".into()];
    set.rows = vec![vec![Some("1".into())]];
    state.results = vec![set];
    state.recent_export_dirs = vec![dir.to_string_lossy().into_owned()];

    state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
    let dialog = state.export_dialog.as_ref().expect("dialog");
    assert_eq!(dialog.format, pgx_db::export::Format::Csv);
    assert!(dialog.path.ends_with("export.csv"));
    assert!(dialog.path.starts_with(dir.to_string_lossy().as_ref()));
    state.reduce(Action::ExportDialogField(false));
    assert_eq!(state.export_dialog.as_ref().unwrap().field, 0);
    state.reduce(Action::ExportDialogValue(true));
    assert_eq!(
        state.export_dialog.as_ref().unwrap().format,
        pgx_db::export::Format::Tsv
    );
    assert!(
        state
            .export_dialog
            .as_ref()
            .unwrap()
            .path
            .ends_with("export.tsv")
    );
    state.reduce(Action::ExportDialogField(true));
    state.reduce(Action::ExportDialogChar('!'));
    assert!(
        state
            .export_dialog
            .as_ref()
            .unwrap()
            .path
            .ends_with("export.tsv!")
    );
    state.reduce(Action::ExportDialogBackspace);
    state.reduce(Action::ExportDialogSubmit);
    assert!(state.export_dialog.is_none());
    assert!(
        state.status_message.contains("exported 1 rows"),
        "{}",
        state.status_message
    );
    assert!(std::path::Path::new(&state.recent_export_dirs[0]).is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn export_dialog_submit_requires_path_without_closing() {
    let mut state = AppState::default();
    let mut set = ResultSet::new("select id".into(), std::time::Duration::ZERO);
    set.columns = vec!["id".into()];
    set.rows = vec![vec![Some("1".into())]];
    state.results = vec![set];
    state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
    state.export_dialog.as_mut().unwrap().path.clear();
    state.reduce(Action::ExportDialogSubmit);
    assert_eq!(state.status_message, "export path required");
    assert!(state.export_dialog.is_some());
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn command_success_keeps_config_save_failure_suffix() {
    let mut state = AppState::default();
    state.config_path = Some(std::env::temp_dir());
    run_command(&mut state, "keymap reset");
    assert!(state.status_message.contains("keymap reset"));
    assert!(state.status_message.contains("config save failed"));
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn copy_wizard_preview_mapping_and_read_only_guard() {
    let dir = std::env::temp_dir().join(format!("pgx-copy-wizard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("users.csv");
    std::fs::write(&file, "id,email\n1,alpha\n2,beta\n").unwrap();
    let mut state = AppState::default();
    state.reduce(Action::CopyWizardOpen);
    assert!(state.copy_wizard.is_some());
    state.reduce(Action::CopyWizardField(true));
    state.reduce(Action::CopyWizardField(true));
    state.reduce(Action::CopyWizardChar('u'));
    assert_eq!(state.copy_wizard.as_ref().unwrap().table, "u");
    state.reduce(Action::CopyWizardBackspace);
    state.copy_wizard.as_mut().unwrap().table = "users".into();
    state.reduce(Action::CopyWizardField(true));
    state.copy_wizard.as_mut().unwrap().path = file.to_string_lossy().into_owned();
    state.reduce(Action::CopyWizardChar('x'));
    state.reduce(Action::CopyWizardBackspace);
    let preview = &state.copy_wizard.as_ref().unwrap().preview;
    assert!(
        preview
            .iter()
            .any(|line| line.contains("mapping: id, email")),
        "{preview:?}"
    );
    assert!(
        preview.iter().any(|line| line.contains("row: 1,alpha")),
        "{preview:?}"
    );
    // Export preview uses catalog columns.
    state
        .tree_nodes
        .insert("public.users".into(), table("public", "users"));
    state.rebuild_completion_snapshot();
    state.reduce(Action::CopyWizardCycleDirection);
    assert_eq!(
        state.copy_wizard.as_ref().unwrap().direction,
        super::CopyDirection::Export
    );
    let preview = &state.copy_wizard.as_ref().unwrap().preview;
    assert!(
        preview.iter().any(|line| line.contains("export: users")),
        "{preview:?}"
    );
    // Read-only rejects imports.
    state.reduce(Action::CopyWizardCycleDirection);
    state.read_only = true;
    state.reduce(Action::CopyWizardSubmit);
    assert!(state.copy_wizard.is_some(), "wizard kept on rejection");
    assert!(
        state.status_message.contains("read-only"),
        "{}",
        state.status_message
    );
    state.read_only = false;
    state.reduce(Action::CopyWizardSubmit);
    assert!(state.copy_wizard.is_none());
    let request = state.pending_copy.as_ref().expect("copy queued");
    assert_eq!(request.table, "users");
    assert_eq!(request.direction, super::CopyDirection::Import);
    state.copy_running = true;
    state.reduce(Action::CancelCopy);
    assert!(state.pending_cancel_copy);
    state.reduce(Action::DbEvent(DbEvent::CopyDone {
        ok: false,
        message: "cancelled".into(),
    }));
    assert!(!state.copy_running);
    assert!(!state.pending_cancel_copy);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn terminal_theme_import_and_diff_command_validation() {
    let dir = std::env::temp_dir().join(format!("pgx-theme-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scheme = dir.join("xresources.conf");
    std::fs::write(
        &scheme,
        "*.background: #101010\n*.foreground: #eeeeee\n*.color4: #123456\n*.color1: #ff0000\n",
    )
    .unwrap();
    let mut state = AppState::default();
    run_command(&mut state, &format!("theme import {}", scheme.display()));
    assert_eq!(state.theme_name, "custom");
    assert_eq!(state.theme.accent, "#123456");
    assert_eq!(state.theme.error, "#ff0000");
    assert!(state.custom_theme.is_some());
    run_command(&mut state, "diff only-one");
    assert!(
        state.status_message.contains("usage: :diff"),
        "{}",
        state.status_message
    );
    run_command(&mut state, "copywizard");
    assert!(state.copy_wizard.is_some());
    run_command(&mut state, "snippets manage");
    assert!(state.snippet_manager.is_some());
    state.reduce(Action::SnippetManagerCancel);
    run_command(&mut state, "keymap");
    assert!(state.keymap_editor.is_some());
    state.reduce(Action::KeymapEditorCancel);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn snippet_manager_create_edit_delete() {
    let dir = std::env::temp_dir().join(format!("pgx-snippet-manager-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = AppState::default();
    state.snippets_path = Some(dir.join("snippets.toml"));
    state.reduce(Action::SnippetManagerOpen);
    state.reduce(Action::SnippetManagerNew);
    for ch in "count".chars() {
        state.reduce(Action::SnippetManagerChar(ch));
    }
    state.reduce(Action::SnippetManagerField(true));
    for ch in "select count(*) from users".chars() {
        state.reduce(Action::SnippetManagerChar(ch));
    }
    state.reduce(Action::SnippetManagerField(true));
    for ch in "row counter".chars() {
        state.reduce(Action::SnippetManagerChar(ch));
    }
    state.reduce(Action::SnippetManagerSave);
    assert_eq!(
        state.snippets.get("count").map(|s| s.body.as_str()),
        Some("select count(*) from users")
    );
    assert!(dir.join("snippets.toml").exists());
    state.reduce(Action::SnippetManagerEdit);
    assert!(state.snippet_manager.as_ref().unwrap().editing.is_some());
    state
        .snippet_manager
        .as_mut()
        .unwrap()
        .editing
        .as_mut()
        .unwrap()
        .field = 1;
    for ch in " limit 10".chars() {
        state.reduce(Action::SnippetManagerChar(ch));
    }
    state.reduce(Action::SnippetManagerSave);
    assert!(
        state
            .snippets
            .get("count")
            .unwrap()
            .body
            .ends_with(" limit 10")
    );
    state.reduce(Action::SnippetManagerDelete);
    assert!(state.snippets.get("count").is_none());
    state.reduce(Action::SnippetManagerCancel);
    assert!(state.snippet_manager.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn keymap_editor_rebinds_detects_conflict_and_resets() {
    let mut state = AppState::default();
    state.reduce(Action::KeymapEditorOpen);
    let entries = state.keymap_entries();
    let undo_index = entries.iter().position(|(id, _, _)| id == "undo").unwrap();
    state.keymap_editor.as_mut().unwrap().selected = undo_index;
    state.reduce(Action::KeymapEditorCaptureStart);
    state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Ctrl(
        'z',
    )));
    state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Enter));
    assert!(
        state.keymap_overrides.contains_key("undo"),
        "{:?}",
        state.keymap_overrides
    );
    assert!(matches!(
        state.keymap.lookup(&[pgx_edit::keymap::Key::Ctrl('z')]),
        Some(pgx_edit::command::Command::Undo)
    ));
    // Conflict with an existing binding is reported, not applied.
    let before = state.keymap_overrides.clone();
    state.reduce(Action::KeymapEditorCaptureStart);
    state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Char(
        'h',
    )));
    state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Enter));
    assert!(state.keymap_editor.as_ref().unwrap().conflict.is_some());
    assert_eq!(state.keymap_overrides, before);
    state.reduce(Action::KeymapEditorClear);
    assert!(!state.keymap_overrides.contains_key("undo"));
    state.reduce(Action::KeymapEditorReset);
    assert!(state.keymap_overrides.is_empty());
    state.reduce(Action::KeymapEditorCancel);
    assert!(state.keymap_editor.is_none());
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn macro_record_save_play_and_danger_guard() {
    let mut state = AppState::default();
    state.connected = true;
    run_command(&mut state, "macro record daily");
    assert!(state.macro_recording.is_some());
    state.launch_request(super::RunRequest {
        sql: "select 1".into(),
        start: 0,
    });
    state.running = false;
    run_command(&mut state, "macro stop");
    assert!(state.macro_recording.is_none());
    assert_eq!(state.macros.get("daily").unwrap().body, "select 1");
    state.reduce(Action::MacroManagerOpen);
    assert!(state.macro_manager.is_some());
    state.reduce(Action::MacroManagerPlay);
    assert!(state.pending_run.is_some());
    assert!(state.macro_manager.is_none());
    // Dangerous macro still uses the confirm dialog.
    state.pending_run = None;
    state.running = false;
    run_command(&mut state, "macro add dangerous drop table users");
    state.play_macro("dangerous");
    assert!(state.pending_confirm.is_some());
    assert!(state.pending_run.is_none());
    state.reduce(Action::ConfirmDangerous);
    assert!(state.pending_run.is_some());
    // Palette can open macro manager.
    state.reduce(Action::PickerOpenCommands);
    assert!(
        state
            .picker
            .items
            .iter()
            .any(|item| item.value == "macro_manager")
    );
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn session_saves_and_restores_per_connection() {
    let mut state = AppState::default();
    let identity_a = "u@a:5432/db?sslmode=prefer";
    let identity_b = "u@b:5432/db?sslmode=prefer";
    state.reduce(Action::DbEvent(DbEvent::Connected {
        label: "a".into(),
        identity: identity_a.into(),
    }));
    state.editor = pgx_edit::editor::EditorState::new("select 42");
    state.sync_active_tab();
    state.layout.tree_width = 0.3;
    state.last_sql = Some("select 42".into());
    state.history_selected = 4;
    state.reduce(Action::DbEvent(DbEvent::SetExpanded(Some(true))));
    // Switching to B persists A's session.
    state.reduce(Action::DbEvent(DbEvent::Connected {
        label: "b".into(),
        identity: identity_b.into(),
    }));
    let saved = state.sessions.get(identity_a).expect("session A saved");
    assert_eq!(saved.tabs[0].text, "select 42");
    assert_eq!(saved.tree_width, Some(0.3));
    assert_eq!(saved.last_query.as_deref(), Some("select 42"));
    assert!(saved.expanded);
    assert!(!state.expanded_mode);
    assert!(!state.grid.expanded);
    // Switching back restores it.
    state.editor = pgx_edit::editor::EditorState::new("-- B");
    state.layout.tree_width = 0.15;
    state.last_sql = None;
    state.reduce(Action::DbEvent(DbEvent::Connected {
        label: "a".into(),
        identity: identity_a.into(),
    }));
    assert_eq!(state.editor.buffer.text(), "select 42");
    assert_eq!(state.layout.tree_width, 0.3);
    assert_eq!(state.last_sql.as_deref(), Some("select 42"));
    assert!(state.expanded_mode);
    assert!(state.grid.expanded);
    assert!(state.status_message.contains("session restored"));
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn connection_manager_duplicate_rename_copy_and_test() {
    let dir = std::env::temp_dir().join(format!("pgx-conn-actions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut state = AppState::default();
    state.connections_path = Some(dir.join("connections.toml"));
    state.connections.upsert(
        SavedConnection::new(
            "dev",
            "localhost",
            5432,
            "ada",
            None,
            "app",
            pgx_db::config::SslMode::Prefer,
        )
        .unwrap(),
    );
    state.reduce(Action::ConnDuplicate);
    assert!(state.connections.get("dev-2").is_some());
    assert_eq!(state.status_message, "duplicated as dev-2");
    state.reduce(Action::ConnSelect(0));
    state.reduce(Action::ConnCopyHandle);
    assert_eq!(
        state.pending_clipboard.as_deref(),
        Some("ada@localhost:5432/app")
    );
    state.reduce(Action::ConnTest);
    assert_eq!(
        state
            .pending_conn_test
            .as_ref()
            .map(|entry| entry.name.as_str()),
        Some("dev")
    );
    // Typing a new name in the rename prompt renames the selected entry.
    state.reduce(Action::ConnSelect(0));
    state.reduce(Action::ConnRename);
    assert_eq!(state.mode, Mode::Command);
    assert_eq!(state.command, "conn rename ");
    for ch in "primary".chars() {
        state.reduce(Action::CommandInsert(ch));
    }
    state.reduce(Action::CommandSubmit);
    assert!(state.connections.get("primary").is_some());
    assert!(state.connections.get("dev").is_none());
    state.last_connection = Some("primary".into());
    // Explicit old/new rename validation keeps the existing entry.
    run_command(&mut state, "conn rename missing nope");
    assert_eq!(state.status_message, "no such connection: missing");
    // Rename updates last_connection when it pointed at the old name.
    state.connections.upsert(
        SavedConnection::new(
            "primary",
            "localhost",
            5432,
            "ada",
            None,
            "app",
            pgx_db::config::SslMode::Prefer,
        )
        .unwrap(),
    );
    state.last_connection = Some("primary".into());
    run_command(&mut state, "conn rename primary prod");
    assert_eq!(state.last_connection.as_deref(), Some("prod"));
    assert!(state.connections.get("prod").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn sort_reset_drag_anchor_notify_badge_pager_flags_and_dialog_actions() {
    let mut state = AppState::default();
    let mut set = ResultSet::new("select id".into(), std::time::Duration::ZERO);
    set.columns = vec!["id".into()];
    set.rows = vec![
        vec![Some("3".into())],
        vec![Some("1".into())],
        vec![Some("2".into())],
    ];
    state.results = vec![set];
    state.grid.col = 0;
    state.reduce(Action::GridSort);
    assert_eq!(state.results[0].rows[0][0].as_deref(), Some("3"));
    assert_eq!(state.results[0].rows[1][0].as_deref(), Some("2"));
    state.reduce(Action::GridSortReset);
    assert_eq!(state.results[0].rows[0][0].as_deref(), Some("3"));
    assert_eq!(state.results[0].rows[1][0].as_deref(), Some("1"));
    assert_eq!(state.results[0].rows[2][0].as_deref(), Some("2"));
    assert!(state.status_message.contains("original order"));
    state.reduce(Action::GridDragStart(2));
    assert_eq!(state.grid_drag_col, Some(2));
    state.reduce(Action::GridDragEnd);
    assert!(state.grid_drag_col.is_none());

    // Unseen NOTIFY badge resets when opening the inbox panel.
    state.reduce(Action::DbEvent(DbEvent::Notify {
        channel: "jobs".into(),
        payload: "done".into(),
    }));
    assert_eq!(state.notifications_unseen, 1);
    state.reduce(Action::PanelSwitch(PanelTab::Output));
    assert_eq!(state.notifications_unseen, 0);

    // Pager search toggles and submit records flags.
    state.reduce(Action::PagerOpen);
    state.reduce(Action::PagerSearchStart);
    for ch in "ID".chars() {
        state.reduce(Action::PagerSearchChar(ch));
    }
    state.reduce(Action::PagerSearchToggleRegex);
    state.reduce(Action::PagerSearchToggleCase);
    state.reduce(Action::PagerSearchSubmit);
    assert!(state.pager.search_regex);
    assert!(state.pager.case_sensitive);
    assert!(state.pager.status.contains("re"), "{}", state.pager.status);
    assert!(state.pager.status.contains("Aa"), "{}", state.pager.status);
    state.reduce(Action::PagerClose);

    // Dangerous statement modal actions.
    state.connected = true;
    state.confirm_dangerous = true;
    state.editor = pgx_edit::editor::EditorState::new("drop table users");
    state.reduce(Action::Run(false));
    assert!(state.pending_confirm.is_some());
    state.reduce(Action::CancelDangerous);
    assert!(state.pending_confirm.is_none());
    state.reduce(Action::Run(false));
    state.reduce(Action::ConfirmDangerous);
    assert!(state.pending_run.is_some());
    assert!(state.pending_confirm.is_none());

    // Connecting cancel request flag.
    state.connecting = true;
    state.reduce(Action::CancelConnect);
    assert!(state.pending_cancel_connect);
    state.reduce(Action::CancelDangerous);

    // Syntax hints feature flag persists through command line.
    run_command(&mut state, "set syntax-hints on");
    assert!(state.syntax_hints);
    run_command(&mut state, "set syntax-hints off");
    assert!(!state.syntax_hints);

    // :export with no args opens dialog; :export csv path writes directly.
    let dir = std::env::temp_dir().join(format!("pgx-export-cmd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("out.csv");
    run_command(&mut state, "export");
    assert!(state.export_dialog.is_some());
    state.reduce(Action::ExportDialogCancel);
    run_command(&mut state, &format!("export csv {}", file.display()));
    assert!(file.exists());
    // :schema export writes SVG when the graph has tables.
    state
        .schema_graph
        .tables
        .push(pgx_db::schema_graph::GraphTable {
            schema: "public".into(),
            name: "users".into(),
            columns: Vec::new(),
        });
    let svg = dir.join("schema.svg");
    run_command(&mut state, &format!("schema export {}", svg.display()));
    assert!(std::fs::read_to_string(&svg).unwrap().contains("<svg"));
    // :config export imports portable keymap/macros.
    let portable = dir.join("portable.toml");
    run_command(&mut state, &format!("config export {}", portable.display()));
    assert!(portable.exists());
    state.keymap_overrides.clear();
    state.macros = pgx_db::macros::Macros::default();
    run_command(&mut state, &format!("config import {}", portable.display()));
    assert!(portable.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reconnect_countdown_error_assistant_and_palette_hints() {
    let mut state = AppState::default();
    state.reduce(Action::DbEvent(DbEvent::Connected {
        label: "postgres://u:***@h/db".into(),
        identity: "u@h:5432/db?sslmode=prefer".into(),
    }));
    assert!(state.last_connected_at.is_some());
    state.reduce(Action::DbEvent(DbEvent::Disconnected));
    assert!(state.connection_lost);
    assert_eq!(state.reconnect_remaining, 5);
    for _ in 0..4 {
        state.reduce(Action::ReconnectTick);
    }
    assert_eq!(state.reconnect_remaining, 1);
    assert!(state.connection_lost);
    state.reduce(Action::ReconnectTick);
    assert!(!state.connection_lost);
    assert!(state.pending_reconnect);
    // Error assistant adds a copyable HINT row and status hint.
    state.reduce(Action::DbEvent(DbEvent::Error {
        message: "password authentication failed for user \"pgx\"".into(),
        position: None,
        buffer_start: 0,
        txn: "Idle".into(),
    }));
    assert_eq!(state.results[0].columns, vec!["kind", "error"]);
    assert!(
        state.results[0]
            .rows
            .iter()
            .any(|row| row[0].as_deref() == Some("HINT"))
    );
    assert!(
        state.status_message.contains("hint:"),
        "{}",
        state.status_message
    );
    // Palette has key hints and context-aware result commands first.
    state.focus = Pane::Results;
    state.reduce(Action::PickerOpenCommands);
    assert!(state.picker.items.iter().any(|item| item.hint == "Space r"));
    let first = &state.picker.items[0].value;
    assert!(
        first.starts_with("copy_")
            || first.starts_with("export_")
            || matches!(
                first.as_str(),
                "columns" | "pin_result" | "compare_plans" | "lineage"
            ),
        "unexpected first palette item: {first}"
    );
}

#[test]
fn cursor_chunks_accumulate_results_and_finish_on_results() {
    let mut state = AppState {
        connected: true,
        running: true,
        ..AppState::default()
    };
    state.reduce(Action::DbEvent(DbEvent::ResultChunk(
        pgx_db::exec::ResultChunk {
            columns: vec!["n".into()],
            rows: vec![vec![Some("1".into())], vec![Some("2".into())]],
            row_count: 2,
            truncated: false,
        },
    )));
    assert!(state.streaming_result);
    assert!(state.running);
    assert_eq!(state.results[0].columns, ["n"]);
    assert_eq!(state.results[0].rows.len(), 2);
    assert_eq!(state.status_message, "fetching rows… 2");
    state.reduce(Action::DbEvent(DbEvent::ResultChunk(
        pgx_db::exec::ResultChunk {
            columns: vec!["n".into()],
            rows: vec![vec![Some("3".into())]],
            row_count: 3,
            truncated: true,
        },
    )));
    assert_eq!(state.results[0].rows.len(), 3);
    assert!(state.results[0].truncated);
    assert_eq!(state.status_message, "fetching rows… 3+");
    state.reduce(Action::DbEvent(DbEvent::Results {
        sets: vec![{
            let mut set = ResultSet::new("3 rows".into(), std::time::Duration::from_millis(4));
            set.columns = vec!["n".into()];
            set.rows = vec![
                vec![Some("1".into())],
                vec![Some("2".into())],
                vec![Some("3".into())],
            ];
            set.truncated = true;
            set
        }],
        elapsed: std::time::Duration::from_millis(4),
        txn: "Idle".into(),
        sql: Some("select generate_series(1, 3)".into()),
    }));
    assert!(!state.streaming_result);
    assert!(!state.running);
    assert_eq!(state.results[0].rows.len(), 3);
    assert_eq!(
        state.result_sql.as_deref(),
        Some("select generate_series(1, 3)")
    );
}

#[test]
fn server_notice_surfaces_in_notifications_and_toast() {
    let mut state = AppState::default();
    state.reduce(Action::DbEvent(DbEvent::Notice {
        severity: "notice".into(),
        message: "relation \"missing\" does not exist, skipping".into(),
    }));
    assert_eq!(state.notifications.len(), 1);
    assert_eq!(state.notifications[0].channel, "NOTICE");
    assert!(state.notifications[0].payload.contains("does not exist"));
    assert_eq!(state.notifications_unseen, 1);
    assert!(state.status_message.contains("relation"));
    assert!(!state.toasts.history().is_empty());
}

#[test]
fn toggle_sidebar_and_keyboard_resize_steps() {
    let mut state = AppState::default();
    let before = state.layout.tree_width;
    state.reduce(Action::ResizeTreeStep(1));
    assert!(state.layout.tree_width > before);
    state.reduce(Action::ToggleTree);
    assert!(state.layout.tree_hidden);
    let rects = pgx_ui::layout::compute(ratatui::layout::Rect::new(0, 0, 100, 40), &state.layout);
    assert_eq!(rects.tree.width, 0);
    assert_eq!(rects.main.width, 100);
    state.reduce(Action::ToggleTree);
    assert!(!state.layout.tree_hidden);
}

#[test]
fn range_selection_copies_tsv_block_and_escape_clears() {
    let mut state = AppState::default();
    let mut set = pgx_db::result::ResultSet::new("select".into(), std::time::Duration::ZERO);
    set.columns = vec!["a".into(), "b".into()];
    set.rows = vec![
        vec![Some("1".into()), Some("x".into())],
        vec![Some("2".into()), Some("y".into())],
    ];
    state.results = vec![set];
    state.grid.selection_anchor = Some((0, 0));
    state.grid.row = 1;
    state.grid.col = 1;
    state.reduce(Action::GridCopyCell);
    assert_eq!(state.pending_clipboard.as_deref(), Some("1\tx\n2\ty"));
    assert_eq!(state.status_message, "2×2 selection copied");
    state.reduce(Action::GridCancel);
    assert_eq!(state.grid.selection_anchor, None);
}

#[test]
fn header_sort_column_sets_cursor_and_toggles_direction() {
    let mut state = AppState::default();
    let mut set = pgx_db::result::ResultSet::new("select".into(), std::time::Duration::ZERO);
    set.columns = vec!["a".into(), "b".into()];
    set.rows = vec![
        vec![Some("2".into()), Some("b".into())],
        vec![Some("1".into()), Some("a".into())],
    ];
    state.results = vec![set];
    state.reduce(Action::GridSortColumn(0));
    assert_eq!(state.grid.col, 0);
    assert_eq!(state.grid.sort, Some((0, true)));
    assert_eq!(state.results[0].rows[0][0].as_deref(), Some("2"));
    state.reduce(Action::GridSortColumn(0));
    assert_eq!(state.grid.sort, Some((0, false)));
    assert_eq!(state.results[0].rows[0][0].as_deref(), Some("1"));
}

#[test]
fn duplicate_row_parses_quoted_values_and_nulls() {
    let parsed = parse_row_assignments(r#"id=3 name="Ada Lovelace" note=NULL"#);
    assert_eq!(
        parsed,
        vec![
            ("id".to_owned(), "3".to_owned()),
            ("name".to_owned(), "\"Ada Lovelace\"".to_owned()),
            ("note".to_owned(), "NULL".to_owned()),
        ]
    );
}
