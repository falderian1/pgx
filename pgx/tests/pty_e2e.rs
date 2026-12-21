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
    _home: TempHome,
    exited: bool,
}

impl Session {
    fn spawn(tag: &str, cols: u16, rows: u16) -> Self {
        let home = TempHome::new(tag);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("open pty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_pgx"));
        // Unreachable local port: the UI starts in disconnected mode quickly
        // and never touches any real database.
        cmd.arg("postgres://pgx:pgx@127.0.0.1:1/pgx_test");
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
            _home: home,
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
}
