//! An MCP server that lets AI agents use a TI-Nspire calculator: files, documents, Python programs, screenshots
//! and key presses.
//!
//! [`NspireServer`] implements the tools over any [`Backend`]; the `nspire-mcp` binary serves it on stdio with
//! [`Nspired`] (the `nspired` daemon when it runs, otherwise USB directly). Tests use a simulator backend.
//!
//! Safety: the server never installs an operating system, refuses to create anything named like
//! `Exit Test Mode.tns` (the document that ends Press-to-Test), never deletes folders recursively, and touches
//! the local filesystem only at the absolute paths given to `upload_file` and `download_file`.

mod backend;
mod errors;
mod local;
mod paths;
mod preview;
mod server;

pub use backend::{Backend, Nspired};
pub use server::{Limits, NspireServer};
