//! `subl` build tool and package manager library.
//!
//! The binary in `main.rs` is a thin clap shell over these modules:
//!
//! * [`manifest`] — parse and validate `Subl.toml` (a TOML subset).
//! * [`resolve`]  — version requirements, dependency resolution, conflicts.
//! * [`registry`] — the local filesystem package registry and package hashes.
//! * [`lock`]     — `Subl.lock` read/write and hash verification.
//! * [`build`]    — mount dependencies, compile the project, drive a backend.

pub mod build;
pub mod lock;
pub mod manifest;
pub mod registry;
pub mod resolve;

/// The manifest file name.
pub const MANIFEST_NAME: &str = "Subl.toml";
/// The lockfile name.
pub const LOCK_NAME: &str = "Subl.lock";
