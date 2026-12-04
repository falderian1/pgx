mod action;
mod config;
mod event;

use action::{Action, AppState};
use anyhow::Result;
use config::Config;
use crossterm::{
    cursor::Show,
    event::{
        self as ct_event, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
        EnableMouseCapture, Event, KeyEventKind,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use pgx_ui::{command, editor, layout::compute, status, theme::Theme, which_key};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::Rect,
    style::Style,
    widgets::{Block, Borders},
};
use signal_hook::{consts::SIGTERM, iterator::Signals};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

type TerminalBackend = CrosstermBackend<io::Stdout>;

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste,
            Show
        );
    }
}

fn main() -> Result<()> {
    install_panic_hook();
    let terminated = install_signal_hook();
    let config = Config::load();

    let mut state = AppState::default();
    state.layout.tree_width = config.tree_width;
    state.layout.editor_height = config.editor_height;
    let theme = Theme::builtin(&config.theme);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let backend = TerminalBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let _guard = TerminalGuard;
    let mut clipboard = arboard::Clipboard::new().ok();

    while !terminated.load(Ordering::SeqCst) && !state.quit {
        if state.dirty {
            terminal.draw(|frame| draw(frame, &state, &theme))?;
            state.dirty = false;
        }

        if ct_event::poll(Duration::from_millis(200))? {
            let event = ct_event::read()?;
            if matches!(
                &event,
                Event::Key(key) if key.kind == KeyEventKind::Press
            ) || matches!(
                &event,
                Event::Mouse(_) | Event::Resize(_, _) | Event::Paste(_)
            ) {
                let size = terminal.size()?;
                let area = Rect::new(0, 0, size.width, size.height);
                let rects = compute(area, &state.layout);
                for action in event::from_event(event, &state, &rects, (size.width, size.height)) {
                    if matches!(action, Action::ForcePanic) {
                        panic!("forced panic test");
                    }
                    state.reduce(action);
                }
                if let Some(clip) = clipboard.as_mut() {
                    let _ = clip.set_text(state.editor.register.get().to_owned());
                }
            }
        }
    }

    Ok(())
}

fn draw(frame: &mut Frame<'_>, state: &AppState, theme: &Theme) {
    let rects = compute(frame.area(), &state.layout);
    let focused = state.focus;

    editor::render(frame, rects.editor, &state.editor, theme);

    for (pane, rect, label) in [
        (pgx_ui::layout::Pane::Tree, rects.tree, "schema"),
        (pgx_ui::layout::Pane::Results, rects.results, "results"),
    ] {
        let color = if pane == focused {
            theme.accent()
        } else {
            theme.muted()
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(color))
            .title(label)
            .style(Style::new().fg(theme.foreground()));
        frame.render_widget(block, rect);
    }

    let mode = if state.mode == action::Mode::Command {
        state.mode.label()
    } else {
        state.editor.mode.label()
    };
    status::render(frame, rects.status, state.focus.label(), mode, theme);
    command::render(
        frame,
        rects.command,
        state.mode == action::Mode::Command,
        &state.command,
        theme,
    );

    if !state.key_prefix.is_empty() {
        let height = 8.min(rects.editor.height);
        let popup = Rect {
            x: rects.editor.x + 1,
            y: rects.editor.y + rects.editor.height.saturating_sub(height + 1),
            width: 42.min(rects.editor.width.saturating_sub(2)),
            height,
        };
        which_key::render(frame, popup, &state.key_prefix, &state.keymap, theme);
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste,
            Show
        );
        default_hook(info);
    }));
}

fn install_signal_hook() -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut signals) = Signals::new([SIGTERM]) {
        let hook = flag.clone();
        std::thread::spawn(move || {
            for _ in signals.forever() {
                hook.store(true, Ordering::SeqCst);
            }
        });
    }
    flag
}
