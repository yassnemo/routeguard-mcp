//! Read-only Astro analysis shared by the RouteGuard CLI and MCP server.

mod discovery;
mod graph;
mod layout;
mod parsers;
mod pipeline;
mod resolution;
mod routes;
mod rules;
mod sitemap;

pub mod config;
pub mod errors;
pub mod models;

pub use discovery::Workspace;
pub use models::ScanResult;
pub use pipeline::{ScanOptions, scan, scan_with_cancel};

/// Persistence boundary for consumers that want to maintain historical snapshots.
pub trait ScanStore {
    /// Error returned by the storage backend.
    type Error;
    /// Record a completed scan with an optional source revision.
    fn record(&mut self, revision: Option<&str>, result: &ScanResult) -> Result<(), Self::Error>;
}
