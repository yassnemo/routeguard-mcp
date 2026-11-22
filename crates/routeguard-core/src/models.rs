//! Versioned scan records and diagnostic evidence.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! values {
    ($(#[$doc:meta])* $name:ident { $($variant:ident),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    };
}

values!(
    /// Framework detected by RouteGuard.
    Framework { Astro }
);
values!(
    /// Role of a discovered file.
    SourceKind {
        Page,
        Endpoint,
        Component,
        Configuration,
        Sitemap,
        Asset,
        Other
    }
);
values!(
    /// Route behavior before URL resolution.
    RouteKind {
        Static,
        Dynamic,
        Endpoint,
        DynamicEndpoint
    }
);
values!(
    /// Classification based on URL syntax and local asset evidence.
    LinkKind {
        Internal,
        External,
        Relative,
        Fragment,
        Asset,
        Dynamic,
        Invalid
    }
);
values!(
    /// Result of matching a destination to the inventory.
    Resolution {
        Matched,
        Missing,
        Unresolved,
        Ignored,
        Invalid
    }
);
values!(
    /// Severity independently of certainty.
    Severity {
        Info,
        Warning,
        Error
    }
);
values!(
    /// Certainty of a diagnostic.
    Status {
        Confirmed,
        Potential,
        Unresolved
    }
);
values!(
    /// Source of a link or finding.
    Extractor {
        Astro,
        Oxc,
        Html,
        Filesystem,
        Config,
        Xml,
        Resolver,
        Graph
    }
);
values!(
    /// Kind of a statement in diagnostic evidence.
    EvidenceKind {
        ObservedFact,
        AnalysisResult,
        UnresolvedAssumption,
        SuggestedAction
    }
);
values!(
    /// Effective Astro URL style.
    TrailingSlash {
        Framework,
        Always,
        Never,
        Ignore
    }
);
values!(
    /// State of the optional sitemap comparison.
    SitemapStatus {
        Disabled,
        NotConfigured,
        Compared,
        Unavailable
    }
);

/// Portable, project-relative source position. Line and column are one-based.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, JsonSchema)]
pub struct SourceLocation {
    pub file: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub byte_start: Option<usize>,
    pub byte_end: Option<usize>,
}

impl SourceLocation {
    pub(crate) fn file(path: &str) -> Self {
        Self {
            file: path.into(),
            line: None,
            column: None,
            byte_start: None,
            byte_end: None,
        }
    }
}

/// Effective project settings.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProjectMetadata {
    pub name: String,
    pub framework: Framework,
    pub base_path: String,
    pub trailing_slash: TrailingSlash,
}

/// Discovered source file metadata.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SourceFile {
    pub path: String,
    pub kind: SourceKind,
    pub size_bytes: u64,
}

/// A segment can contain a literal, an affixed parameter, or an optional rest parameter.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RouteSegment {
    Literal {
        value: String,
    },
    Parameter {
        name: String,
        prefix: String,
        suffix: String,
    },
    Rest {
        name: String,
    },
}

/// Parsed Astro dynamic route pattern.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RoutePattern {
    pub segments: Vec<RouteSegment>,
    pub known_paths: Vec<String>,
    pub exhaustive: bool,
}

/// Normalized file-based route and its origin.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Route {
    pub id: String,
    pub path: String,
    pub framework: Framework,
    pub kind: RouteKind,
    pub resolution: Resolution,
    pub pattern: Option<RoutePattern>,
    pub source: SourceLocation,
}

/// Extracted navigation relationship and its resolution.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct NavigationLink {
    pub source: SourceLocation,
    pub raw_destination: Option<String>,
    pub normalized_destination: Option<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
    pub kind: LinkKind,
    pub resolution: Resolution,
    pub owning_route: Option<String>,
    pub target_route: Option<String>,
    pub extractor: Extractor,
}

/// Route vertex and its directed degree.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct GraphNode {
    pub route_id: String,
    pub incoming: usize,
    pub incoming_from_other_routes: usize,
    pub outgoing: usize,
    pub reachable_from_root: bool,
}

/// One deduplicated directed edge and all observed source positions.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub sources: Vec<SourceLocation>,
}

/// Navigation graph and coverage counts.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct NavigationGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub root_routes: usize,
    pub reachable_routes: usize,
    pub weak_components: usize,
    pub unresolved_links: usize,
    pub unowned_links: usize,
}

/// An attributed observation, conclusion, assumption, or action.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DiagnosticEvidence {
    pub kind: EvidenceKind,
    pub extractor: Extractor,
    pub detail: String,
    pub target: Option<String>,
    pub related_locations: Vec<SourceLocation>,
}

/// A read-only, evidence-backed remediation suggestion.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SuggestedFix {
    pub description: String,
    pub affected_file: String,
    pub proposed_action: String,
    pub evidence: String,
    pub confidence_category: Status,
}

/// Stable finding and the evidence used to derive it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Diagnostic {
    pub id: String,
    pub rule_code: String,
    pub severity: Severity,
    pub status: Status,
    pub message: String,
    pub evidence: Vec<DiagnosticEvidence>,
    pub source_location: SourceLocation,
    pub suggested_fixes: Vec<SuggestedFix>,
}

/// Filesystem traversal counters.
#[derive(Default, Debug, Serialize, Deserialize, JsonSchema)]
pub struct DiscoveryStats {
    pub files_discovered: usize,
    pub files_read: usize,
    pub oversized_files: usize,
    pub errors: usize,
    pub limit_reached: bool,
}

/// One local sitemap comparison, if available.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SitemapSummary {
    pub status: SitemapStatus,
    pub path: Option<String>,
    pub entries: usize,
    pub missing: usize,
    pub stale: usize,
    pub unresolved: usize,
}

/// Counts and completeness indicators suitable for compact tool responses.
#[derive(Default, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanSummary {
    pub files: usize,
    pub routes: usize,
    pub links: usize,
    pub diagnostics: usize,
    pub by_severity: BTreeMap<Severity, usize>,
    pub by_status: BTreeMap<Status, usize>,
    pub route_inventory_complete: bool,
    pub source_analysis_complete: bool,
}

/// Version and performance metadata. Durations are volatile.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanMetadata {
    pub schema_version: u32,
    pub duration_ms: u64,
    pub stage_us: BTreeMap<String, u64>,
    pub completeness_notes: Vec<String>,
    pub response_limit: usize,
}

/// Complete, deterministically ordered report shared by all entry points.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanResult {
    pub project: ProjectMetadata,
    pub metadata: ScanMetadata,
    pub summary: ScanSummary,
    pub discovery: DiscoveryStats,
    pub files: Vec<SourceFile>,
    pub routes: Vec<Route>,
    pub links: Vec<NavigationLink>,
    pub graph: NavigationGraph,
    pub sitemap: SitemapSummary,
    pub diagnostics: Vec<Diagnostic>,
}
