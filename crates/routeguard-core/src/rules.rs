use crate::{
    models::*,
    parsers::Issue,
    resolution::{Resolver, path_key},
    sitemap::Sitemap,
};
use std::collections::{BTreeMap, BTreeSet};

struct Finding<'a> {
    code: &'static str,
    severity: Severity,
    status: Status,
    message: &'static str,
    location: &'a SourceLocation,
    extractor: Extractor,
    target: Option<&'a str>,
    basis: &'static str,
    suggestion: &'static str,
    related: Vec<SourceLocation>,
}

fn stable_id(code: &str, location: &SourceLocation, target: Option<&str>, basis: &str) -> String {
    // FNV-1a over length-prefixed fields gives reproducible IDs across platforms.
    let mut hash = 0xcbf29ce484222325_u64;
    let offset = location
        .byte_start
        .or(location.line)
        .unwrap_or_default()
        .to_string();
    for field in [
        code,
        location.file.as_str(),
        &offset,
        target.unwrap_or(""),
        basis,
    ] {
        for byte in (field.len() as u64)
            .to_le_bytes()
            .into_iter()
            .chain(field.bytes())
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    format!("{code}-{hash:016x}")
}

impl Finding<'_> {
    fn diagnostic(self) -> Diagnostic {
        let id = stable_id(self.code, self.location, self.target, self.basis);
        let basis_kind = match self.status {
            Status::Confirmed => EvidenceKind::AnalysisResult,
            Status::Potential | Status::Unresolved => EvidenceKind::UnresolvedAssumption,
        };
        Diagnostic {
            id,
            rule_code: self.code.into(),
            severity: self.severity,
            status: self.status,
            message: self.message.into(),
            source_location: self.location.clone(),
            evidence: vec![
                DiagnosticEvidence {
                    kind: EvidenceKind::ObservedFact,
                    extractor: self.extractor,
                    detail: "The indicated source record was observed during this scan.".into(),
                    target: self.target.map(str::to_owned),
                    related_locations: self.related,
                },
                DiagnosticEvidence {
                    kind: basis_kind,
                    extractor: self.extractor,
                    detail: self.basis.into(),
                    target: self.target.map(str::to_owned),
                    related_locations: vec![],
                },
            ],
            suggested_fixes: vec![SuggestedFix {
                description: self.suggestion.into(),
                affected_file: self.location.file.clone(),
                proposed_action: "review_source".into(),
                evidence: self.basis.into(),
                confidence_category: self.status,
            }],
        }
    }
}

fn navigation(links: &[NavigationLink], findings: &mut Vec<Diagnostic>) {
    for link in links {
        let (code, severity, status, message, basis, suggestion) = match link.resolution {
            Resolution::Missing => (
                "RG001",
                Severity::Error,
                Status::Confirmed,
                "Internal destination has no matching route.",
                "The static destination matched neither an inventoried route nor a public asset or applicable dynamic pattern.",
                "Verify the destination against the project's routes and correct the reference or add the intended route.",
            ),
            Resolution::Unresolved => (
                "RG002",
                Severity::Info,
                Status::Unresolved,
                "Internal destination could not be resolved.",
                match (link.kind, link.normalized_destination.is_some()) {
                    (LinkKind::Dynamic, _) => {
                        "The destination depends on an expression or an attribute spread."
                    }
                    (LinkKind::Relative, false) => {
                        "A relative destination requires a definite owning page URL."
                    }
                    _ => {
                        "A dynamic route, a collision or incomplete route inventory prevents a definite match."
                    }
                },
                "Inspect the source expression, owning page or route configuration for the intended destination.",
            ),
            Resolution::Invalid => (
                "RG007",
                Severity::Warning,
                Status::Confirmed,
                "Link destination is not a supported valid URL.",
                "The destination could not be normalized under the local URL syntax and size bounds.",
                "Check the URL for invalid percent escapes, control characters or malformed syntax.",
            ),
            _ => continue,
        };
        findings.push(
            Finding {
                code,
                severity,
                status,
                message,
                location: &link.source,
                extractor: link.extractor,
                target: link.normalized_destination.as_deref(),
                basis,
                suggestion,
                related: vec![],
            }
            .diagnostic(),
        );
    }
}

fn sitemap_rules(
    routes: &[Route],
    sitemap: &mut Sitemap,
    resolver: &Resolver<'_>,
    exclusions: &BTreeSet<String>,
    findings: &mut Vec<Diagnostic>,
) {
    if sitemap.summary.status != SitemapStatus::Compared {
        return;
    }
    for route in routes
        .iter()
        .filter(|route| route.kind == RouteKind::Static)
    {
        let Some(key) = path_key(&route.path) else {
            continue;
        };
        if exclusions.contains(&key) || sitemap.entries.contains_key(&key) {
            continue;
        }
        let Some(path) = &sitemap.summary.path else {
            continue;
        };
        sitemap.summary.missing += 1;
        let location = SourceLocation::file(path);
        findings.push(Finding {
            code: "RG003", severity: Severity::Warning, status: Status::Confirmed,
            message: "Static page is absent from the configured sitemap.",
            location: &location, extractor: Extractor::Xml, target: Some(&key),
            basis: "The inventoried static page is absent from the successfully parsed local urlset and is not excluded.",
            suggestion: "Add the page to the sitemap source or configure its exclusion if the omission is intentional.",
            related: vec![route.source.clone()],
        }.diagnostic());
    }
    for (key, location) in &sitemap.entries {
        if exclusions.contains(key) {
            continue;
        }
        let (status, _, asset) = resolver.lookup(key);
        if status == Resolution::Matched || asset {
            continue;
        }
        let status = if status == Resolution::Missing {
            sitemap.summary.stale += 1;
            Status::Confirmed
        } else {
            sitemap.summary.unresolved += 1;
            Status::Unresolved
        };
        findings.push(Finding {
            code: "RG004",
            severity: if status == Status::Confirmed { Severity::Warning } else { Severity::Info },
            status,
            message: if status == Status::Confirmed { "Sitemap destination has no matching route." } else { "Sitemap destination could not be resolved." },
            location, extractor: Extractor::Xml, target: Some(key),
            basis: if status == Status::Confirmed { "A local sitemap loc matched neither an inventoried route, a public asset nor an applicable dynamic pattern." }
                else { "Dynamic routing, collisions or incomplete inventory prevent a definite sitemap match." },
            suggestion: "Verify the destination in the sitemap source and update or remove the entry if it is stale.",
            related: vec![],
        }.diagnostic());
    }
}

fn unlinked(
    routes: &[Route],
    graph: &NavigationGraph,
    root: &str,
    incomplete: bool,
    findings: &mut Vec<Diagnostic>,
) {
    let nodes: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .map(|node| (node.route_id.as_str(), node))
        .collect();
    for route in routes.iter().filter(|route| {
        route.kind == RouteKind::Static
            && route.path.trim_end_matches('/') != root.trim_end_matches('/')
    }) {
        let Some(node) = nodes.get(route.id.as_str()) else {
            continue;
        };
        if node.incoming_from_other_routes > 0 {
            continue;
        }
        findings.push(Finding {
            code: "RG005", severity: Severity::Info, status: Status::Potential,
            message: "Static page has no observed incoming navigation.",
            location: &route.source, extractor: Extractor::Graph, target: Some(&route.path),
            basis: if incomplete { "No proven incoming edge from another page was found. Incomplete source or route evidence may hide links." }
                else { "No proven incoming edge from another page was found in the static navigation graph." },
            suggestion: "Check whether this page is intentionally isolated or should be linked from a relevant page.",
            related: vec![],
        }.diagnostic());
    }
}

fn duplicates(routes: &[Route], resolver: &Resolver<'_>, findings: &mut Vec<Diagnostic>) {
    let by_id: BTreeMap<_, _> = routes
        .iter()
        .map(|route| (route.id.as_str(), &route.source))
        .collect();
    for (target, conflicts) in resolver.duplicate_static() {
        let locations: Vec<_> = conflicts
            .iter()
            .filter_map(|id| by_id.get(id).map(|&value| value.clone()))
            .collect();
        let Some(location) = locations.first() else {
            continue;
        };
        findings.push(Finding {
            code: "RG006", severity: Severity::Error, status: Status::Confirmed,
            message: "Multiple source files produce the same normalized route.",
            location, extractor: Extractor::Filesystem, target: Some(target),
            basis: "Multiple Astro route files of the same precedence normalize to this destination.",
            suggestion: "Choose which source should own this route and rename or remove the conflicting route.",
            related: locations.iter().skip(1).take(20).cloned().collect(),
        }.diagnostic());
    }
}

pub(crate) struct RuleInput<'a> {
    pub routes: &'a [Route],
    pub links: &'a [NavigationLink],
    pub graph: &'a NavigationGraph,
    pub root: &'a str,
    pub resolver: &'a Resolver<'a>,
    pub issues: &'a [Issue],
    pub sitemap_exclusions: &'a BTreeSet<String>,
    pub include_potential: bool,
}

pub(crate) fn evaluate(input: RuleInput<'_>, sitemap: &mut Sitemap) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    navigation(input.links, &mut diagnostics);
    sitemap_rules(
        input.routes,
        sitemap,
        input.resolver,
        input.sitemap_exclusions,
        &mut diagnostics,
    );
    duplicates(input.routes, input.resolver, &mut diagnostics);
    if input.include_potential {
        unlinked(
            input.routes,
            input.graph,
            input.root,
            !input.issues.is_empty()
                || input.graph.unresolved_links > 0
                || input.graph.unowned_links > 0,
            &mut diagnostics,
        );
    }
    for issue in input.issues.iter().chain(sitemap.issue.iter()) {
        diagnostics.push(Finding {
            code: "RG008", severity: Severity::Warning, status: Status::Unresolved,
            message: "A source construct or input could not be fully analyzed.",
            location: &issue.location, extractor: issue.extractor, target: None,
            basis: issue.kind.description(),
            suggestion: "Review the indicated source or parser limitation before relying on related analysis.",
            related: vec![],
        }.diagnostic());
    }
    diagnostics.sort_by(|a, b| {
        (&a.source_location, &a.rule_code, &a.id).cmp(&(&b.source_location, &b.rule_code, &b.id))
    });
    diagnostics.dedup_by(|a, b| a.id == b.id);
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_ids_separate_fields_and_remain_stable() {
        let file = SourceLocation::file("file.astro");
        let id = stable_id("RG001", &file, Some("/old"), "reason");
        assert_eq!(id, stable_id("RG001", &file, Some("/old"), "reason"));
        assert_ne!(id, stable_id("RG001", &file, Some("/new"), "reason"));
        assert_ne!(id, stable_id("RG002", &file, Some("/old"), "reason"));
    }
}
