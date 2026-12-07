//! Sublimation Omega language server.
//!
//! The crate is split into a transport layer (JSON-RPC framing), a document
//! store (UTF-16 position mapping and incremental edits), an analysis layer
//! (compile/cache plus span mapping) and protocol handlers.

pub mod analysis;
pub mod builtins;
pub mod context;
pub mod documents;
pub mod handlers;
pub mod incremental;
pub mod locals;
pub mod server;
pub mod transport;
pub mod typeinfo;
pub mod uri;

pub use server::Server;
