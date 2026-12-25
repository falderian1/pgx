//! Layer-3 PTY smoke tests: drive the real binary through a pseudo-terminal.

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "pgx-pty-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    parser: vt100::Parser,
    rx: Receiver<Vec<u8>>,
    raw: Vec<u8>,
    home_path: PathBuf,
    _home: Option<TempHome>,
    exited: bool,
}

impl Session {
    fn spawn(tag: &str, cols: u16, rows: u16) -> Self {
        Self::spawn_with(
            tag,
            cols,
            rows,
            &["postgres://pgx:pgx@127.0.0.1:1/pgx_test"],
            &[],
        )
    }

    fn spawn_with(
        tag: &str,
        cols: u16,
        rows: u16,
        args: &[&str],
        extra_env: &[(&str, String)],
    ) -> Self {
        let home = TempHome::new(tag);
        let mut session = Self::spawn_in(&home, cols, rows, args, extra_env);
        session._home = Some(home);
        session
    }

    fn spawn_with_home(home: &TempHome, cols: u16, rows: u16) -> Self {
        Self::spawn_in(
            home,
            cols,
            rows,
            &["postgres://pgx:pgx@127.0.0.1:1/pgx_test"],
            &[],
        )
    }

    fn spawn_in(
        home: &TempHome,
        cols: u16,
        rows: u16,
        args: &[&str],
        extra_env: &[(&str, String)],
    ) -> Self {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("open pty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_pgx"));
        for arg in args {
            cmd.arg(arg);
        }
        cmd.env_clear();
        cmd.env("TERM", "xterm-256color");
        cmd.env(
            "PATH",
            std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
        );
        cmd.env("HOME", &home.path);
        cmd.env("XDG_CONFIG_HOME", home.path.join("config"));
        cmd.env("XDG_DATA_HOME", home.path.join("data"));
        cmd.env("LANG", "C.UTF-8");
        cmd.env("LC_ALL", "C.UTF-8");
        for (key, value) in extra_env {
            cmd.env(key, value);
        }
        let child = pair.slave.spawn_command(cmd).expect("spawn pgx");
        drop(pair.slave);

        let writer = pair.master.take_writer().expect("pty writer");
        let mut reader = pair.master.try_clone_reader().expect("pty reader");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            master: pair.master,
            writer,
            child,
            parser: vt100::Parser::new(rows, cols, 0),
            rx,
            raw: Vec::new(),
            home_path: home.path.clone(),
            _home: None,
            exited: false,
        }
    }

    fn poll(&mut self, timeout: Duration) -> bool {
        match self.rx.recv_timeout(timeout) {
            Ok(chunk) => {
                self.raw.extend_from_slice(&chunk);
                self.parser.process(&chunk);
                true
            }
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => false,
        }
    }

    fn drain(&mut self) {
        while let Ok(chunk) = self.rx.recv_timeout(Duration::from_millis(50)) {
            self.raw.extend_from_slice(&chunk);
            self.parser.process(&chunk);
        }
    }

    fn screen(&self) -> String {
        self.parser.screen().contents()
    }

    fn config_path(&self) -> PathBuf {
        self.home_path
            .join("config")
            .join("pgx")
            .join("config.toml")
    }

    /// Read until the screen has been stable for about 80 ms.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut last = self.screen();
        let mut stable_since = Instant::now();
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let wait = (deadline - now).min(Duration::from_millis(25));
            if self.poll(wait) {
                let screen = self.screen();
                if screen != last {
                    last = screen;
                    stable_since = Instant::now();
                }
            } else if stable_since.elapsed() >= Duration::from_millis(80) {
                break;
            }
        }
    }

    fn wait_for(&mut self, needle: &str, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            if self.screen().contains(needle) {
                self.settle();
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {needle:?}\n--- screen ---\n{}\n--- raw tail ---\n{}",
                    self.screen(),
                    String::from_utf8_lossy(&self.raw[self.raw.len().saturating_sub(2000)..])
                );
            }
            self.poll(Duration::from_millis(20));
        }
    }

    fn send(&mut self, keys: &str) {
        self.writer
            .write_all(keys.as_bytes())
            .expect("write keys to pty");
        self.writer.flush().expect("flush pty");
        self.settle();
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("resize pty");
        self.parser.set_size(rows, cols);
        self.settle();
    }

    fn terminate(&mut self, signal: &str) {
        let pid = self.child.process_id().expect("child pid");
        let status = std::process::Command::new("/usr/bin/kill")
            .arg(format!("-{signal}"))
            .arg(pid.to_string())
            .status()
            .expect("run /usr/bin/kill");
        assert!(status.success(), "kill -{signal} failed: {status:?}");
    }

    fn wait_exit(&mut self, timeout: Duration) -> portable_pty::ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait().expect("try_wait child") {
                Some(status) => {
                    self.exited = true;
                    self.drain();
                    return status;
                }
                None if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    panic!(
                        "timed out waiting for pgx to exit\n--- screen ---\n{}",
                        self.screen()
                    );
                }
                None => {
                    self.poll(Duration::from_millis(20));
                }
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.exited {
            let _ = self.child.kill();
        }
    }
}

#[test]
fn pty_drives_help_paste_resize_tiny_and_clean_quit() {
    let mut s = Session::spawn("smoke", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));
    assert!(s.screen().contains("CASUAL"), "{}", s.screen());
    assert!(s.screen().contains("not connected"), "{}", s.screen());
    let raw = String::from_utf8_lossy(&s.raw);
    assert!(raw.contains("\x1b[?1049h"), "entered alternate screen");
    assert!(raw.contains("\x1b[?2004h"), "enabled bracketed paste");
    assert!(raw.contains("\x1b[?1000h"), "enabled mouse capture");

    // Ctrl-p opens the command palette; help is reachable without modal keys.
    s.send("\x10");
    s.wait_for("commands:", Duration::from_secs(2));
    s.send("help");
    s.send("\r");
    assert!(s.screen().contains("pgx help"), "{}", s.screen());
    s.send("\x1b");
    assert!(s.screen().contains("No results"), "{}", s.screen());

    // Theme entries are available from the palette too.
    s.send("\x10");
    s.send("theme: petrol");
    s.send("\r");
    s.wait_for("theme: petrol", Duration::from_secs(2));

    // Idle Space opens the which-key menu directly.
    s.send(" ");
    s.wait_for("Ctrl-Space while typing", Duration::from_secs(2));
    s.send(" ");
    s.wait_for("CASUAL", Duration::from_secs(2));

    // Enter starts casual editing; Esc returns to idle where Space works.
    s.send("\r");
    s.wait_for("EDIT", Duration::from_secs(2));
    s.send("\x1b[200~select 42;\x1b[201~");
    assert!(s.screen().contains("select 42"), "{}", s.screen());
    s.send("\x1b");
    s.wait_for("CASUAL", Duration::from_secs(2));

    s.resize(60, 20);
    s.wait_for("No results", Duration::from_secs(2));
    assert!(s.screen().contains("Query"), "{}", s.screen());

    s.resize(10, 4);
    s.wait_for("pgx:", Duration::from_secs(2));
    s.resize(100, 30);
    s.wait_for("No results", Duration::from_secs(2));

    // Ctrl-c quits when idle even while casual text editing is active.
    s.send("\x03");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
    let raw = String::from_utf8_lossy(&s.raw);
    assert!(raw.contains("\x1b[?1049l"), "left alternate screen");
    assert!(raw.contains("\x1b[?2004l"), "disabled bracketed paste");
    assert!(raw.contains("\x1b[?1000l"), "disabled mouse capture");
}

#[test]
fn pty_mouse_click_focuses_results_pane() {
    let mut s = Session::spawn("mouse", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));
    assert!(s.screen().contains("editor idle"), "{}", s.screen());

    // SGR left press/release inside the results pane.
    s.send("\x1b[<0;60;22M");
    s.send("\x1b[<0;60;22m");
    s.wait_for("results idle", Duration::from_secs(2));

    // Right click opens the grid context menu.
    s.send("\x1b[<2;60;22M");
    s.send("\x1b[<2;60;22m");
    s.wait_for("copy cell", Duration::from_secs(2));
    s.send("\x1b");
    s.wait_for("No results", Duration::from_secs(2));

    s.send("\x03");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
}

#[test]
fn pty_forced_panic_restores_terminal() {
    let mut s = Session::spawn("panic", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));

    // F12 is the app's forced-panic test hook.
    s.send("\x1b[24~");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(
        !status.success(),
        "forced panic should exit non-zero: {status:?}"
    );
    let raw = String::from_utf8_lossy(&s.raw);
    assert!(
        raw.contains("\x1b[?1049l"),
        "left alternate screen on panic"
    );
    assert!(
        raw.contains("\x1b[?2004l"),
        "disabled bracketed paste on panic"
    );
    assert!(
        raw.contains("\x1b[?1000l"),
        "disabled mouse capture on panic"
    );
}

#[test]
fn pty_sigterm_restores_terminal_and_exits() {
    let mut s = Session::spawn("sigterm", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));
    s.terminate("TERM");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
    let raw = String::from_utf8_lossy(&s.raw);
    assert!(raw.contains("\x1b[?1049l"), "left alternate screen");
    assert!(raw.contains("\x1b[?2004l"), "disabled bracketed paste");
    assert!(raw.contains("\x1b[?1000l"), "disabled mouse capture");
}

#[test]
fn pty_sigint_restores_terminal_and_exits() {
    let mut s = Session::spawn("sigint", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));
    s.terminate("INT");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
    let raw = String::from_utf8_lossy(&s.raw);
    assert!(raw.contains("\x1b[?1049l"), "left alternate screen");
    assert!(raw.contains("\x1b[?2004l"), "disabled bracketed paste");
}

#[test]
fn pty_resize_during_help_overlay_and_rapid_resizes() {
    let mut s = Session::spawn("resize", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));
    s.send("?");
    s.wait_for("pgx help", Duration::from_secs(2));
    s.resize(40, 12);
    s.wait_for("pgx help", Duration::from_secs(2));
    s.resize(8, 3);
    s.wait_for("pgx:", Duration::from_secs(2));
    s.resize(100, 30);
    s.wait_for("pgx help", Duration::from_secs(2));
    for (cols, rows) in [(60, 20), (80, 24), (40, 12), (100, 30)] {
        s.resize(cols, rows);
    }
    s.send("\x1b");
    s.wait_for("No results", Duration::from_secs(2));
    s.send("\x03");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
}

#[test]
fn pty_bracketed_paste_keeps_newlines_unicode_and_literal_question_mark() {
    let mut s = Session::spawn("paste", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));
    s.send("\r");
    s.wait_for("EDIT", Duration::from_secs(2));
    s.send("\x1b[200~select '??' as mark,\n  '日本語' as text;\x1b[201~");
    assert!(s.screen().contains("??"), "{}", s.screen());
    assert!(s.screen().contains("日本語"), "{}", s.screen());
    assert!(s.screen().contains("mark"), "{}", s.screen());
    s.send("\x1b");
    s.wait_for("CASUAL", Duration::from_secs(2));
    assert!(!s.screen().contains("pgx help"), "{}", s.screen());
    s.send("\x03");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
}

#[test]
fn pty_live_watch_runs_cancels_and_quits_cleanly() {
    let Ok(url) = std::env::var("PGX_TEST_URL") else {
        return;
    };
    let mut s = Session::spawn_with("watch-live", 100, 30, &[url.as_str()], &[]);
    s.wait_for("connected", Duration::from_secs(5));
    s.send("\r");
    s.wait_for("EDIT", Duration::from_secs(2));
    s.send("\x1b[200~select 42 as answer;\x1b[201~");
    s.send("\x1b\r");
    s.wait_for("42", Duration::from_secs(5));
    s.send("\x1b[200~\n\\watch 1\n\x1b[201~");
    s.send("\x1b\r");
    s.wait_for("watching ·", Duration::from_secs(5));

    // First Ctrl-c cancels the watch loop; second quits the idle application.
    s.send("\x03");
    s.wait_for("cancelled", Duration::from_secs(5));
    s.send("\x03");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(status.success(), "exit status {status:?}");
}

#[test]
fn pty_cli_flags_fail_fast_without_entering_tui() {
    let mut s = Session::spawn_with("cli-flag", 80, 24, &["--unknown"], &[]);
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(!status.success(), "unknown flag should fail: {status:?}");
    let text = String::from_utf8_lossy(&s.raw);
    assert!(text.contains("unknown flag"), "{text}");
    assert!(
        !text.contains("\x1b[?1049h"),
        "must not enter alternate screen"
    );

    let mut s = Session::spawn_with("cli-c", 80, 24, &["-c"], &[]);
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(!status.success(), "missing -c arg should fail: {status:?}");
    let text = String::from_utf8_lossy(&s.raw);
    assert!(text.contains("-c requires"), "{text}");

    let mut s = Session::spawn_with(
        "cli-f-missing",
        80,
        24,
        &[
            "-f",
            "/tmp/pgx-pty-missing-script.sql",
            "postgres://pgx:pgx@127.0.0.1:1/pgx_test",
        ],
        &[],
    );
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(!status.success(), "missing -f file should fail: {status:?}");
    let text = String::from_utf8_lossy(&s.raw);
    assert!(text.contains("cannot read"), "{text}");
    assert!(
        !text.contains("\x1b[?1049h"),
        "must not enter alternate screen"
    );

    let mut s = Session::spawn_with(
        "cli-readonly",
        80,
        24,
        &[
            "--read-only",
            "-c",
            "select 1",
            "postgres://pgx:pgx@127.0.0.1:1/pgx_test",
        ],
        &[],
    );
    let status = s.wait_exit(Duration::from_secs(5));
    assert!(
        !status.success(),
        "unreachable --read-only should fail: {status:?}"
    );
    let text = String::from_utf8_lossy(&s.raw);
    assert!(text.contains("connect failed"), "{text}");
    assert!(
        !text.contains("\x1b[?1049h"),
        "must not enter alternate screen"
    );
}

#[test]
fn pty_live_osc52_copy_and_editor_roundtrip() {
    let Ok(url) = std::env::var("PGX_TEST_URL") else {
        return;
    };
    let editor_home = TempHome::new("editor");
    let script = editor_home.path.join("editor.sh");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '\\n-- edited-by-script\\n' >> \"$1\"\n",
    )
    .expect("write editor script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
            .expect("chmod editor script");
    }
    let mut s = Session::spawn_with(
        "live",
        100,
        30,
        &[url.as_str()],
        &[("EDITOR", script.display().to_string())],
    );
    s.wait_for("connected", Duration::from_secs(5));
    s.send("\r");
    s.wait_for("EDIT", Duration::from_secs(2));
    s.send("\x1b[200~select 42 as answer;\x1b[201~");
    s.send("\x1b\r");
    s.wait_for("42", Duration::from_secs(5));

    s.send("\x1b[<0;60;22M");
    s.send("\x1b[<0;60;22m");
    s.wait_for("results idle", Duration::from_secs(2));
    s.send("y");
    s.wait_for("cell copied", Duration::from_secs(2));
    let raw = String::from_utf8_lossy(&s.raw);
    assert!(
        raw.contains("\x1b]52;c;"),
        "OSC52 escape missing in raw stream"
    );

    s.send("\x1b[<0;50;8M");
    s.send("\x1b[<0;50;8m");
    s.send("\x1b[200~\n\\e\n\x1b[201~");
    s.send("\x1b\r");
    s.wait_for("-- edited-by-script", Duration::from_secs(5));
    s.send("\x03");
    let _ = s.wait_exit(Duration::from_secs(3));
}

#[test]
fn pty_live_cli_file_and_read_only_execution() {
    let Ok(url) = std::env::var("PGX_TEST_URL") else {
        return;
    };
    let home = TempHome::new("cli-live");
    let script = home.path.join("query.sql");
    fs::write(&script, "select 7 as seven;\n").expect("write SQL script");
    let script_arg = script.display().to_string();

    let mut s = Session::spawn_with("live-file", 80, 24, &["-f", &script_arg, &url], &[]);
    let status = s.wait_exit(Duration::from_secs(10));
    assert!(status.success(), "-f query should succeed: {status:?}");
    let text = String::from_utf8_lossy(&s.raw);
    assert!(text.contains('7'), "missing query output: {text}");

    let mut s = Session::spawn_with(
        "live-readonly",
        80,
        24,
        &[
            "--read-only",
            "-c",
            "select current_setting('transaction_read_only') as ro",
            &url,
        ],
        &[],
    );
    let status = s.wait_exit(Duration::from_secs(10));
    assert!(
        status.success(),
        "--read-only query should succeed: {status:?}"
    );
    let text = String::from_utf8_lossy(&s.raw);
    assert!(text.contains("on"), "read-only setting not on: {text}");
}

#[test]
fn pty_design_picker_previews_persists_and_restores() {
    let mut s = Session::spawn("design-picker", 100, 30);
    s.wait_for("No results", Duration::from_secs(5));

    s.send("\x10");
    s.send("designs");
    s.send("\r");
    s.wait_for("designs:", Duration::from_secs(2));
    assert!(
        s.screen().contains("Beacon"),
        "missing Beacon:\n{}",
        s.screen()
    );
    s.send("\x1b[B");
    s.wait_for("preview design: atrium", Duration::from_secs(2));
    assert!(
        s.screen().contains('╭'),
        "Atrium should use rounded chrome:\n{}",
        s.screen()
    );
    assert!(!s.config_path().exists(), "preview must not persist config");
    s.send("\x1b");
    s.wait_for("design preview cancelled", Duration::from_secs(2));
    assert!(
        s.screen().contains('┌'),
        "Esc should restore plain chrome:\n{}",
        s.screen()
    );
    assert!(
        !s.screen().contains('╭'),
        "rounded chrome leaked after cancel"
    );
    assert!(!s.config_path().exists(), "cancel must not persist config");

    s.send("\x10");
    s.send("design");
    s.send("\r");
    s.wait_for("designs:", Duration::from_secs(2));
    s.send("\x1b[B");
    s.wait_for("preview design: atrium", Duration::from_secs(2));
    s.send("\r");
    s.wait_for("design: atrium", Duration::from_secs(2));
    let config = fs::read_to_string(s.config_path()).expect("atrium config written");
    assert!(config.contains("theme = \"atrium\""), "config:\n{config}");
    assert!(
        s.screen().contains('╭'),
        "Atrium chrome not applied:\n{}",
        s.screen()
    );

    s.send("\x10");
    s.send("designs");
    s.send("\r");
    s.wait_for("designs:", Duration::from_secs(2));
    s.send("\x1b[A");
    s.wait_for("preview design: beacon", Duration::from_secs(2));
    s.send("\r");
    s.wait_for("design: beacon", Duration::from_secs(2));
    let config = fs::read_to_string(s.config_path()).expect("beacon config written");
    assert!(config.contains("theme = \"beacon\""), "config:\n{config}");
    assert!(config.contains("compact = true"), "config:\n{config}");
    assert!(
        !s.screen().contains('╭'),
        "Beacon should not use rounded chrome:\n{}",
        s.screen()
    );

    s.send("\x03");
    let status = s.wait_exit(Duration::from_secs(3));
    assert!(
        status.success(),
        "design test should exit cleanly: {status:?}"
    );
}

#[test]
fn pty_design_restores_after_restart() {
    let home = TempHome::new("design-restart");
    {
        let mut s = Session::spawn_with_home(&home, 100, 30);
        s.wait_for("No results", Duration::from_secs(5));
        s.send("\x10");
        s.send("designs");
        s.send("\r");
        s.wait_for("designs:", Duration::from_secs(2));
        s.send("\x1b[B");
        s.wait_for("preview design: atrium", Duration::from_secs(2));
        s.send("\r");
        s.wait_for("design: atrium", Duration::from_secs(2));
        assert!(
            s.screen().contains('╭'),
            "Atrium chrome missing:\n{}",
            s.screen()
        );
        s.send("\x03");
        assert!(s.wait_exit(Duration::from_secs(3)).success());
        let config = fs::read_to_string(s.config_path()).expect("config saved");
        assert!(config.contains("theme = \"atrium\""), "config:\n{config}");
    }
    {
        let mut s = Session::spawn_with_home(&home, 100, 30);
        s.wait_for("No results", Duration::from_secs(5));
        assert!(
            s.screen().contains('╭'),
            "Atrium chrome not restored after restart:\n{}",
            s.screen()
        );
        s.send("\x10");
        s.send("designs");
        s.send("\r");
        s.wait_for("designs:", Duration::from_secs(2));
        s.send("\x1b[A");
        s.wait_for("preview design: beacon", Duration::from_secs(2));
        s.send("\r");
        s.wait_for("design: beacon", Duration::from_secs(2));
        assert!(!s.screen().contains('╭'), "Beacon chrome should be plain");
        s.send("\x03");
        assert!(s.wait_exit(Duration::from_secs(3)).success());
        let config = fs::read_to_string(s.config_path()).expect("config saved");
        assert!(config.contains("theme = \"beacon\""), "config:\n{config}");
        assert!(config.contains("compact = true"), "config:\n{config}");
    }
    {
        let mut s = Session::spawn_with_home(&home, 100, 30);
        s.wait_for("No results", Duration::from_secs(5));
        assert!(s.screen().contains('┌'), "Beacon plain chrome missing");
        assert!(!s.screen().contains('╭'), "Beacon should not be rounded");
        let config = fs::read_to_string(s.config_path()).expect("config readable");
        assert!(config.contains("compact = true"), "config:\n{config}");
        s.send("\x03");
        assert!(s.wait_exit(Duration::from_secs(3)).success());
    }
}
