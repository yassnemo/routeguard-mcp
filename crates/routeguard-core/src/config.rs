//! RouteGuard TOML configuration and validation.

use crate::{errors::ScanError, models::TrailingSlash};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// Framework selection for discovery.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkSelection {
    #[default]
    Auto,
    Astro,
}

/// Settings read from routeguard.toml at the requested project directory.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub project: ProjectConfig,
    pub scan: DiscoveryConfig,
    pub routes: RouteConfig,
    pub sitemap: SitemapConfig,
    pub diagnostics: DiagnosticConfig,
    pub security: SecurityConfig,
}

/// Framework, contained project directory, and optional base override.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectConfig {
    pub framework: FrameworkSelection,
    pub root: PathBuf,
    pub base_path: Option<String>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            framework: FrameworkSelection::Auto,
            root: ".".into(),
            base_path: None,
        }
    }
}

/// Discovery filters and resource budgets.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiscoveryConfig {
    pub respect_gitignore: bool,
    pub include_hidden: bool,
    pub max_file_size_kb: u64,
    pub max_files: usize,
    pub exclude: ExcludeConfig,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            respect_gitignore: true,
            include_hidden: false,
            max_file_size_kb: 1024,
            max_files: 50_000,
            exclude: ExcludeConfig::default(),
        }
    }
}

/// Project-relative gitignore-style exclusions.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExcludeConfig {
    pub patterns: Vec<String>,
}

/// Route reporting and slash overrides.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RouteConfig {
    pub trailing_slash: TrailingSlash,
    pub include_dynamic: bool,
}

impl Default for RouteConfig {
    fn default() -> Self {
        Self {
            trailing_slash: TrailingSlash::Framework,
            include_dynamic: true,
        }
    }
}

/// Optional local sitemap and deploy-path exclusions.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SitemapConfig {
    pub enabled: bool,
    pub path: PathBuf,
    pub exclude_routes: Vec<String>,
}

impl Default for SitemapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: PathBuf::new(),
            exclude_routes: Vec::new(),
        }
    }
}

/// Potential diagnostics and default MCP response page size.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiagnosticConfig {
    pub include_potential: bool,
    pub max_results: usize,
}

impl Default for DiagnosticConfig {
    fn default() -> Self {
        Self {
            include_potential: true,
            max_results: 100,
        }
    }
}

/// Offline-only settings, validated to reject enabled capabilities.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    pub allow_network: bool,
    pub allow_outside_root: bool,
}

pub(crate) fn local_relative(path: &Path) -> bool {
    path.components().all(|part| match part {
        Component::CurDir => true,
        Component::Normal(value) => value.to_str().is_some_and(|value| {
            !value.contains([':', '\\']) && !value.chars().any(char::is_control)
        }),
        _ => false,
    })
}

impl Config {
    /// Parse TOML and validate settings before scanning.
    pub fn parse(text: &str) -> Result<Self, ScanError> {
        let config: Self = toml::from_str(text).map_err(|error| {
            ScanError::Configuration(format!(
                "invalid TOML at byte {}",
                error.span().map_or(0, |s| s.start)
            ))
        })?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), ScanError> {
        let invalid = |message: &str| ScanError::Configuration(message.into());
        if !local_relative(&self.project.root)
            || self.project.root.as_os_str().is_empty()
            || !local_relative(&self.sitemap.path)
        {
            return Err(invalid(
                "project.root and sitemap.path must stay within the project",
            ));
        }
        if let Some(base) = &self.project.base_path {
            crate::resolution::base_path(base)
                .ok_or_else(|| invalid("project.base_path must be a valid absolute URL path"))?;
        }
        if self.security.allow_network || self.security.allow_outside_root {
            return Err(invalid("network and outside-root access must be disabled"));
        }
        if !(1..=100_000).contains(&self.scan.max_files)
            || !(1..=16_384).contains(&self.scan.max_file_size_kb)
            || !(1..=1_000).contains(&self.diagnostics.max_results)
        {
            return Err(invalid(
                "scan or response limit is outside the supported range",
            ));
        }
        if self
            .scan
            .exclude
            .patterns
            .iter()
            .any(|pattern| pattern.trim().is_empty() || pattern.starts_with(['!', '#']))
        {
            return Err(invalid(
                "scan.exclude.patterns requires nonempty exclusion patterns",
            ));
        }
        if self
            .sitemap
            .exclude_routes
            .iter()
            .any(|path| crate::resolution::base_path(path).is_none())
        {
            return Err(invalid(
                "sitemap.exclude_routes requires absolute URL paths",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_defaults_and_rejects_unsafe_settings() {
        assert!(Config::parse("").is_ok());
        for text in [
            "[security]\nallow_network = true",
            "[project]\nroot = '../sibling'",
            "[project]\nbase_path = '//example.com'",
            "[sitemap]\npath = '/sitemap.xml'",
            "[scan]\nmax_files = 0",
            "[diagnostics]\nmax_results = 9999",
            "[wrong]\nx = 1",
        ] {
            assert!(Config::parse(text).is_err(), "{text}");
        }
    }
}
