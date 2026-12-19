//! Typed query filters with an explicit field allow-list.
//!
//! Capabilities must never interpolate untrusted input into SQL. This crate
//! validates every field against a [`QuerySchema`], coerces values to the
//! declared [`FieldType`], and emits placeholders plus a separate parameter
//! list. Identifiers are restricted to an unambiguous SQL-safe subset.

mod compile;
mod model;
#[cfg(test)]
mod tests;

pub use model::*;
