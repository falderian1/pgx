//! Meta-command support: parsing `\` lines, variable storage, and native
//! implementations of the psql Tier 1 commands over `pg_catalog`.
//!
//! Tier 2 (`\copy`, `\o`, `\i`, `\watch`, `\pset`, `\e`) is deferred to M9.

pub mod commands;
pub mod parse;
pub mod vars;

pub use parse::{Line, MetaCommand, interpolate_line, parse, parse_with_vars};
pub use vars::Vars;
