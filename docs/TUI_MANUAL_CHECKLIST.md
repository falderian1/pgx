# TUI Manual Hardware Checklist

Layer 6 from `docs/TUI_TESTING_PLAN.md`: checks that need a real terminal,
compositor, clipboard owner, or keyboard. Automated layers cover logic,
cycle/render snapshots, PTY lifecycle and gated Postgres integration; this
list is recorded for release sign-off. Do not mark a row passed from CI.

Date: 2026-12-25. Status: **waived for the headless implementation pass;
pending release hardware sign-off**. The development environment has no
graphical session or clipboard daemon. Automated analogues executed on this
date: PTY clean quit/panic/SIGTERM/SIGINT restore with mouse and bracketed
paste disable assertions, SGR mouse focus/context menu, help-overlay resize,
tiny/rapid resize, bracketed unicode/newline paste, OSC52 escape bytes and
`$EDITOR` roundtrip against a temporary local PostgreSQL cluster, plus theme
contrast and unicode width tests. Rows below still require a real terminal
and clipboard owner before release; do not infer a pass from CI.

## Terminal matrix

For each row: version, session type (X11 / Wayland / tmux), pass/fail and
notes.

- [ ] kitty
- [ ] wezterm
- [ ] alacritty
- [ ] foot
- [ ] GNOME Terminal
- [ ] tmux over X11
- [ ] tmux over Wayland

## Checks

- [ ] Start/quit restores prompt, cursor, raw mode, alt screen, mouse capture
      and bracketed paste mode.
- [ ] Panic hook and SIGTERM/SIGINT restore the terminal and exit.
- [ ] `Alt-Enter` and `<space>r` run selection; `Ctrl-Enter` is used where
      the terminal delivers it.
- [ ] Bracketed paste inserts newlines, unicode and literal `?` as text.
- [ ] OSC52 copy emits `ESC ]52;c;<base64> BEL` and the terminal clipboard
      receives the selected cell; `wl-copy` and arboard fallback work.
- [ ] Shift-drag falls back to terminal-native selection.
- [ ] Click focus, wheel scroll, right-click menu and drag resizing work on
      each pane and divider.
- [ ] Resize during an overlay and rapid resizes keep layout and focus sane;
      tiny terminal shows the fallback cleanly.
- [ ] Truecolour themes (vscode, petrol, nord, tokyo, catppuccin) and the
      terminal-palette theme legible on light and dark backgrounds.
- [ ] Box drawing, CJK, emoji and combining marks align without splitting
      graphemes or corrupting gutters.
- [ ] Startup under 100 ms to first frame; typing feels immediate; 100k-row
      grid scroll/search remains smooth.
- [ ] `$EDITOR` roundtrip, `\watch` cancel/quit, and LISTEN/NOTIFY toast work
      without orphaned tasks or terminal corruption.
- [ ] Real database smoke: connect, stream large SELECT, cancel, transaction,
      error caret, mixed-batch DDL refresh, export and reconnect.

## Automated companion coverage

See `docs/TUI_TESTING_PLAN.md` §9 for the test map. Hardware-only OSC52
confirmation and terminal keyboard quirks remain manual even when automated
checks pass.
