//! CLI-mode smoke tests: no database required, launch the real binary.

use std::process::{Command, Output};

fn run(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let home = std::env::temp_dir().join(format!(
        "pgx-cli-smoke-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pgx"));
    cmd.args(args);
    cmd.env_clear();
    cmd.env("HOME", &home);
    cmd.env("XDG_CONFIG_HOME", home.join("config"));
    cmd.env("XDG_DATA_HOME", home.join("data"));
    cmd.env("LANG", "C.UTF-8");
    cmd.env("LC_ALL", "C.UTF-8");
    for (key, value) in envs {
        cmd.env(key, value);
    }
    let output = cmd.output().expect("run pgx binary");
    let _ = std::fs::remove_dir_all(&home);
    output
}

#[test]
fn unknown_flag_and_missing_values_fail_cleanly() {
    let output = run(&["--nope"], &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown flag: --nope"), "{stderr}");

    let output = run(&["-c"], &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("-c requires"), "{stderr}");

    let output = run(&["-f", "/definitely/missing/pgx-script.sql"], &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot read"), "{stderr}");
}

#[test]
fn failed_connect_does_not_leak_password() {
    let output = run(
        &["-c", "select 1"],
        &[
            ("PGHOST", "127.0.0.1"),
            ("PGPORT", "1"),
            ("PGUSER", "pgx"),
            ("PGDATABASE", "pgx_test"),
            ("PGPASSWORD", "supersecret"),
            ("PGSSLMODE", "disable"),
        ],
    );
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("connect failed"), "{stderr}");
    assert!(!stderr.contains("supersecret"), "password leaked: {stderr}");
    assert!(!stdout.contains("supersecret"), "password leaked: {stdout}");
}

#[test]
fn invalid_ssl_mode_fails_instead_of_falling_back() {
    let output = run(
        &["-c", "select 1"],
        &[
            ("PGHOST", "127.0.0.1"),
            ("PGPORT", "1"),
            ("PGUSER", "pgx"),
            ("PGDATABASE", "pgx_test"),
            ("PGPASSWORD", "supersecret"),
            ("PGSSLMODE", "requre"),
        ],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unsupported sslmode"), "{stderr}");
    assert!(!stderr.contains("supersecret"), "password leaked: {stderr}");
}
