//! Answers T3 Code's Linear queries from gonk's ledgers on this machine and writes comments and
//! guarded state changes.
//!
//! T3's server sends Linear GraphQL to a [`door`] on 127.0.0.1. The door refuses everything that
//! is not T3 (another host name, a web page, a missing key), [`document`] bounds what is left,
//! [`operations`] refuses what T3 does not send, and [`schema`] answers the rest from a
//! [`gonk::Gonk`]: the [`ledgers`] this program's certificate may read, each under its short code
//! from [`codes`], and their [`items`], all read over [`quic`]. gonk takes comments and state
//! changes only where the certificate's grant allows them. [`reads`] bounds what
//! one request may cost, [`filter`] turns T3's filter into
//! what gonk can be asked for, and [`cursor`] is how T3 asks for the next page.
#![forbid(unsafe_code)]

pub mod codes;
pub mod config;
pub mod cursor;
pub mod document;
pub mod door;
pub mod drift;
pub mod filter;
pub mod gonk;
pub mod items;
pub mod key;
pub mod ledgers;
pub mod operations;
pub mod quic;
pub mod reads;
pub mod schema;
pub mod text;

/// The T3 Code releases this adapter supports, as T3 tags them, said in the one way every sentence
/// says them. They send the same queries, copied under `tests/t3/` from [`PINNED_T3`].
pub const SUPPORTED_T3: &str = "v0.1.17 and v0.1.18";

/// The release the copies under `tests/t3/` are from, and the name of their directory. The other
/// supported release's files are the same, byte for byte, as `tests/t3/README.md` says.
pub const PINNED_T3: &str = "v0.1.17";
