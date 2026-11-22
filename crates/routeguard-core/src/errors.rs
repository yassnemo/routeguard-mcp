//! Errors that prevent a scan from completing.

use std::io;
use thiserror::Error;

/// Fatal scan and path validation errors. Recoverable failures become diagnostics.
#[derive(Debug, Error)]
pub enum ScanError {
    /// The path cannot be read or resolved.
    #[error("cannot access {path}: {source}")]
    Io { path: String, source: io::Error },
    /// The path is outside the trusted workspace or uses disallowed components.
    #[error("path is outside the authorized workspace or is not allowed")]
    Unauthorized,
    /// The supplied project path is not a directory.
    #[error("project path must be a directory")]
    NotDirectory,
    /// No Astro project markers were found.
    #[error(
        "could not detect Astro; select the astro framework explicitly for a nonstandard layout"
    )]
    UnsupportedFramework,
    /// The scan configuration cannot be applied.
    #[error("invalid configuration: {0}")]
    Configuration(String),
    /// The scan was cancelled by the caller.
    #[error("scan cancelled")]
    Cancelled,
    /// A parser could not be initialized.
    #[error("cannot initialize Astro grammar: {0}")]
    Grammar(#[from] tree_sitter::LanguageError),
}
