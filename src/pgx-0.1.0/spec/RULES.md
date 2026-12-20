# Rules

Behavior the app must keep, learned from corrections. Add one with
`/home/admin/.cargo/bin/rust-anything rules /home/admin/Projects/pgx --add "..."`.

- Native Postgres access only: no libpq and no `psql` subprocess.
- Linux glibc only; Arch Linux, x86_64 and aarch64.
- No `unwrap` outside tests.
