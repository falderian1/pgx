use crate::action::AppState;
use anyhow::Result;
use pgx_db::exec::DbConnection;
use pgx_db::export::append_sets_to_file_pset;
use pgx_db::meta;
use pgx_db::result::ResultSet;
use ratatui::layout::Rect;
use std::env;

/// Convert plain text output into a single-column meta result set.
pub(crate) fn text_result(text: &str) -> Vec<ResultSet> {
    let mut set = ResultSet::new("meta".into(), std::time::Duration::from_secs(0));
    set.columns = vec!["meta".into()];
    for line in text.lines() {
        set.rows.push(vec![Some(line.to_owned())]);
    }
    vec![set]
}

/// Export format selected via `\pset format`, defaulting to CSV.
pub(crate) fn append_redirected_sets(
    path: &std::path::Path,
    sets: &[ResultSet],
    vars: &meta::Vars,
) -> Result<(), String> {
    append_sets_to_file_pset(
        path,
        sets,
        vars.pset_format(),
        vars.pset_null(),
        vars.pset_border(),
    )
}

#[cfg(test)]
pub(crate) fn pset_export_format(vars: &meta::Vars) -> pgx_db::export::Format {
    pgx_db::export::Format::parse(vars.pset_format()).unwrap_or(pgx_db::export::Format::Csv)
}

pub(crate) fn truncate_output(path: &std::path::Path) -> Result<(), String> {
    std::fs::File::create(path)
        .map(|_| ())
        .map_err(|error| format!("cannot create {}: {error}", path.display()))
}

pub(crate) fn append_text_to_file(path: &std::path::Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    writeln!(file, "{text}").map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Run `$VISUAL`/`$EDITOR` on `text` in a temp file; `Some` when changed.
pub(crate) fn external_editor_roundtrip(
    text: &str,
    path: &std::path::Path,
) -> Result<Option<String>, String> {
    let editor = env::var("VISUAL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            env::var("EDITOR")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .ok_or_else(|| "$EDITOR is not set".to_owned())?;
    run_editor(text, path, &editor)
}

pub(crate) fn run_editor(
    text: &str,
    path: &std::path::Path,
    editor: &str,
) -> Result<Option<String>, String> {
    std::fs::write(path, text)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    let outcome = (|| {
        let mut parts = editor.split_whitespace();
        let program = parts.next().ok_or_else(|| "$EDITOR is empty".to_owned())?;
        let status = std::process::Command::new(program)
            .args(parts)
            .arg(path)
            .status()
            .map_err(|error| format!("cannot run {program}: {error}"))?;
        if !status.success() {
            return Err(format!("editor exited with {status}"));
        }
        let edited = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        Ok((edited != text).then_some(edited))
    })();
    let _ = std::fs::remove_file(path);
    outcome
}

pub(crate) fn wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}

/// Copy through `wl-copy` on Wayland; returns false when it is unavailable
/// or fails so the caller can fall back to arboard or OSC 52.
pub(crate) fn wl_copy(text: &str) -> bool {
    wl_copy_with("wl-copy", text)
}

pub(crate) fn wl_copy_with(program: &str, text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let Ok(mut child) = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    let succeeded = child.wait().is_ok_and(|status| status.success());
    wrote && succeeded
}

/// Build the OSC 52 clipboard escape sequence for `text`.
///
/// Emits `CSI 52;c;<base64>;BEL` on stdout. Terminals that do not support
/// it ignore the sequence; those that do (kitty, wezterm, alacritty, foot,
/// GNOME Terminal, tmux passthrough) copy the text.
pub(crate) fn osc52_sequence(text: &str) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        encoded.push(CHARS[(triple >> 18) as usize & 63] as char);
        encoded.push(CHARS[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            encoded.push(CHARS[(triple >> 6) as usize & 63] as char);
        } else {
            encoded.push('=');
        }
        if chunk.len() > 2 {
            encoded.push(CHARS[triple as usize & 63] as char);
        } else {
            encoded.push('=');
        }
    }
    format!("\x1b]52;c;{encoded}\x07")
}

pub(crate) fn osc52_copy(text: &str) {
    use std::io::Write;
    let sequence = osc52_sequence(text);
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(sequence.as_bytes());
    let _ = stdout.flush();
}

/// `\copy table from|to 'file' [with (…)]` in the TUI: client-side streaming.
pub(crate) async fn run_tui_copy(
    connection: &pgx_db::exec::DbConnection,
    args: &[String],
) -> Result<String, String> {
    let command = pgx_db::copy::parse_copy_command(args)?;
    let path = std::path::PathBuf::from(&command.path);
    let result = pgx_db::copy::run_copy_command(connection, &command).await;
    match result {
        Ok(count) => Ok(format!("{count} units copied to {}", path.display())),
        Err(error) => Err(error.message()),
    }
}

pub(crate) fn positional_url(args: &[String]) -> Option<&str> {
    args.iter()
        .map(String::as_str)
        .find(|arg| *arg != "--read-only")
}

/// Apply server-side read-only mode, or explicitly turn it back off.
pub(crate) async fn apply_server_read_only(
    connection: &DbConnection,
    read_only: bool,
) -> Result<(), String> {
    if read_only {
        connection
            .set_read_only()
            .await
            .map_err(|error| error.message())
    } else {
        connection
            .run("SET default_transaction_read_only = off", 1)
            .await
            .map(|_| ())
            .map_err(|error| error.message())
    }
}

/// Reject writes hidden behind `:var` interpolation or `\set` earlier in the
/// same buffer before the run task executes anything.
pub(crate) fn interpolated_sql_is_write(sql: &str, vars: &meta::Vars) -> bool {
    let mut vars = vars.clone();
    let mut batch = String::new();
    for raw in sql.split('\n') {
        let interpolated = meta::interpolate_line(raw, &vars.as_map());
        let trimmed = interpolated.trim_start();
        if trimmed.starts_with('\\') {
            if crate::guard::is_write(&batch) {
                return true;
            }
            batch.clear();
            if let Some(meta::Line::Meta(command)) = meta::parse(trimmed).into_iter().next() {
                match command.name.as_str() {
                    "set" => {
                        let _ = vars.set(&command.args);
                    }
                    "unset" => {
                        let _ = vars.unset(&command.args);
                    }
                    "copy" => {
                        if let Ok(command) = pgx_db::copy::parse_copy_command(&command.args)
                            && command.direction == pgx_db::copy::CopyDirection::From
                        {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
        } else {
            if !batch.is_empty() {
                batch.push('\n');
            }
            batch.push_str(&interpolated);
        }
    }
    crate::guard::is_write(&batch)
}

pub(crate) fn format_clock(secs: u64) -> String {
    let day = secs % 86_400;
    format!("{:02}:{:02}:{:02}", day / 3600, (day % 3600) / 60, day % 60)
}

pub(crate) fn tick_toasts(state: &mut AppState) {
    if state.toasts.tick() {
        state.dirty = true;
    }
}

/// Clamp a popup rectangle into `area`, returning `None` when it would be
/// zero-sized.
pub(crate) fn clamp_popup(area: Rect, x: u16, y: u16, width: u16, height: u16) -> Option<Rect> {
    let width = width.min(area.width);
    let height = height.min(area.height);
    if width == 0 || height == 0 {
        return None;
    }
    let max_x = area.x.saturating_add(area.width.saturating_sub(width));
    let max_y = area.y.saturating_add(area.height.saturating_sub(height));
    Some(Rect {
        x: x.clamp(area.x, max_x),
        y: y.clamp(area.y, max_y),
        width,
        height,
    })
}
