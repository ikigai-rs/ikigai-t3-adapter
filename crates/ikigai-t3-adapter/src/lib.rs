//! Answers T3 Code's Linear queries from gonk's ledgers, read-only, on this machine.
//!
//! T3's server sends Linear GraphQL to a [`door`] on 127.0.0.1. The door refuses everything that
//! is not T3 (another host name, a web page, a missing key), [`document`] bounds what is left, and
//! [`schema`] answers it from a [`gonk::Gonk`]: the [`ledgers`] this program's certificate may read,
//! listed over [`quic`], each under its short code from [`codes`].
#![forbid(unsafe_code)]

pub mod codes;
pub mod config;
pub mod document;
pub mod door;
pub mod gonk;
pub mod key;
pub mod ledgers;
pub mod quic;
pub mod schema;
pub mod text;

/// The one T3 Code release this adapter supports, as T3 tags it. The queries it answers are the
/// ones T3 sends at this tag, copied under `tests/t3/`.
pub const SUPPORTED_T3: &str = "v0.1.17";
