use super::{EventSender, connect_task, run_included_script, termination_signals};
use crate::action::AppState;
use crate::ops::{
    clamp_popup, interpolated_sql_is_write, osc52_sequence, positional_url, pset_export_format,
    run_editor, tick_toasts, wl_copy_with,
};
use pgx_db::{config::ConnectionConfig, export::Format, meta::Vars};
use ratatui::layout::Rect;
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};

#[test]
fn wl_copy_pipes_text_and_reports_failure() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("pgx-wl-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("out.txt");
    let script = dir.join("wl-copy");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ncat > '{}'\n", output.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(wl_copy_with(script.to_str().unwrap(), "a\nb"));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "a\nb");
    assert!(!wl_copy_with("pgx-no-such-wl-copy", "x"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn positional_url_skips_read_only_flag() {
    let args = vec!["--read-only".to_owned(), "postgres://h/db".to_owned()];
    assert_eq!(positional_url(&args), Some("postgres://h/db"));
    let args = vec!["postgres://h/db".to_owned(), "--read-only".to_owned()];
    assert_eq!(positional_url(&args), Some("postgres://h/db"));
    assert_eq!(positional_url(&["--read-only".to_owned()]), None);
}

#[test]
fn termination_signals_cover_interrupt_hangup_quit_and_term() {
    let signals = termination_signals();
    for signal in [SIGTERM, SIGINT, SIGHUP, SIGQUIT] {
        assert!(signals.contains(&signal));
    }
}

#[test]
fn interpolated_read_only_guard_catches_expanded_writes() {
    assert!(!interpolated_sql_is_write("select 1", &Vars::default()));
    assert!(interpolated_sql_is_write("delete from t", &Vars::default()));
    let mut vars = Vars::default();
    vars.set(&["payload".into(), "drop table t".into()])
        .unwrap();
    assert!(interpolated_sql_is_write("select 1; :payload", &vars));
    // Sequential \set hides a write only after interpolation.
    let text = "\\set stmt delete from users\n:stmt";
    assert!(interpolated_sql_is_write(text, &Vars::default()));
    assert!(interpolated_sql_is_write(
        "\\copy users from 'x.csv'",
        &Vars::default()
    ));
    assert!(!interpolated_sql_is_write(
        "\\copy users to 'x.csv'",
        &Vars::default()
    ));
}

#[test]
fn popup_clamp_rejects_zero_size_and_stays_in_area() {
    let area = Rect::new(0, 0, 20, 7);
    assert_eq!(clamp_popup(area, 0, 0, 0, 3), None);
    assert_eq!(clamp_popup(area, 0, 0, 3, 0), None);
    let popup = clamp_popup(area, 100, 100, 30, 10).expect("clamped");
    assert!(popup.x + popup.width <= area.width);
    assert!(popup.y + popup.height <= area.height);
    assert_eq!((popup.x, popup.y, popup.width, popup.height), (0, 0, 20, 7));
}

#[test]
fn toast_tick_marks_dirty_until_expired() {
    let mut state = AppState {
        dirty: false,
        ..AppState::default()
    };
    state.toasts.show("notify: job_done", 2);
    state.dirty = false;
    tick_toasts(&mut state);
    assert!(state.dirty);
    state.dirty = false;
    tick_toasts(&mut state);
    assert!(state.dirty);
    state.dirty = false;
    tick_toasts(&mut state);
    assert!(state.dirty);
    state.dirty = false;
    tick_toasts(&mut state);
    assert!(!state.dirty);
}

#[tokio::test]
async fn connect_task_returns_human_readable_connection_error() {
    let config = ConnectionConfig::from_url("postgres://user@127.0.0.1:1/db?sslmode=disable")
        .expect("valid config");
    let error = match connect_task(config, false).await {
        Ok(_) => panic!("port 1 must refuse the connection"),
        Err(error) => error,
    };
    assert!(!error.is_empty());
    let lower = error.to_lowercase();
    assert!(
        lower.contains("refused") || lower.contains("connect"),
        "unhelpful connect error: {error}"
    );
    assert_ne!(error, "db error", "server details must not be hidden");
}

#[test]
fn pset_format_selects_export_format() {
    let mut vars = Vars::default();
    assert_eq!(pset_export_format(&vars), Format::Csv);
    vars.set_pset("format", Some("tsv")).expect("pset format");
    assert_eq!(pset_export_format(&vars), Format::Tsv);
    vars.set_pset("format", Some("aligned"))
        .expect("aligned psql format");
    assert_eq!(pset_export_format(&vars), Format::Csv);
}

#[test]
fn editor_roundtrip_reports_unchanged_and_failure() {
    let path = std::env::temp_dir().join(format!(
        "pgx-editor-test-{}-{:?}.sql",
        std::process::id(),
        std::thread::current().id()
    ));
    assert_eq!(run_editor("select 1;\n", &path, "true"), Ok(None));
    assert!(!path.exists());
    assert!(run_editor("select 1;\n", &path, "false").is_err());
    assert!(!path.exists());
}

#[tokio::test]
async fn nested_include_applies_output_redirection() {
    let dir = std::env::temp_dir().join(format!(
        "pgx-include-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("deep.out");
    let deeper = dir.join("deeper.sql");
    let inner = dir.join("inner.sql");
    let outer = dir.join("outer.sql");
    std::fs::write(&deeper, format!("\\o {}\n", target.display())).unwrap();
    std::fs::write(&inner, format!("\\i {}\n", deeper.display())).unwrap();
    std::fs::write(&outer, format!("\\i {}\n", inner.display())).unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let sender = EventSender { session: 1, tx };
    let mut vars = Vars::default();
    let mut output = None;
    let mut sets = Vec::new();
    let mut error = None;
    run_included_script(
        None,
        None,
        &mut vars,
        &sender,
        outer.to_str().unwrap(),
        &mut output,
        &mut sets,
        &mut error,
        0,
    )
    .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(output.as_deref(), Some(target.as_path()));
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn osc52_sequence_encodes_clipboard_escape_for_all_padding_lengths() {
    assert_eq!(osc52_sequence(""), "\x1b]52;c;\x07");
    assert_eq!(osc52_sequence("f"), "\x1b]52;c;Zg==\x07");
    assert_eq!(osc52_sequence("fo"), "\x1b]52;c;Zm8=\x07");
    assert_eq!(osc52_sequence("foo"), "\x1b]52;c;Zm9v\x07");
    assert_eq!(osc52_sequence("hello"), "\x1b]52;c;aGVsbG8=\x07");
}
