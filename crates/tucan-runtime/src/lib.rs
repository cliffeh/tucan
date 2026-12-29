//! The HTTP server that tucan embeds in every site it builds, also used by
//! `tucan serve`.
//!
//! `tucan build` doesn't link against this crate: it pastes [`SOURCE`] into the
//! generated program and compiles that with plain `rustc`. So `server.rs` must
//! stay a single self-contained file: no dependencies, no `mod` declarations
//! (other than its `#[cfg(test)]` tests), no `crate::` paths and no inner
//! attributes (`#![...]`).

mod server;

pub use server::*;

/// The source of the server, for embedding in generated programs.
pub const SOURCE: &str = include_str!("server.rs");
