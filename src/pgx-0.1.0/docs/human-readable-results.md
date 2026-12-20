# Human-readable query results

Show query results formatted as a grid or as JSON, with values as returned by
Postgres (no type coercion, no pretty-printing of individual cells).

## Current state

- Results pane already renders a grid with raw values as-is (`pgx-ui/src/results.rs`).
- JSON rendering already exists in `pgx-db`: `export::write_set(&mut out, set, Format::Json)`
  writes a JSON array of objects — values as JSON strings, `NULL` as `null`.
  `Format::Ndjson` writes one object per line.

## Proposed change

- Add a results action/key (e.g. `J` in grid focus, or `:view json`) that renders the
  current `ResultSet` to JSON and shows it in the pager or Output panel.
- Reuse `export::write_set`; no `pgx-db` changes needed.
- Grid stays the default view.

## Cost

- ~30–50 LOC in `pgx/src/action.rs` and `pgx/src/event.rs`, plus one unit test.
- ~10 minutes.

## Notes / limits

- Only the first `ResultSet` is shown; multi-statement results stay separate unless
  wrapped as an array of sets.
- Large results are serialized into an in-memory `String` for the view (same cost
  as JSON export); use export for full-size output.
- Update help (`pgx-ui/src/help.rs`) and which-key popup (`pgx-ui/src/which_key.rs`)
  if a key is added.
