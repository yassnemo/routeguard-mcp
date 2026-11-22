use routeguard_core::{
    ScanOptions, ScanResult, Workspace,
    errors::ScanError,
    models::{LinkKind, Resolution, SitemapStatus, Status},
    scan,
};
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn fixture(name: &str) -> ScanResult {
    scan(
        &Workspace::new(fixtures()).unwrap(),
        name,
        &ScanOptions::default(),
    )
    .unwrap()
}

fn findings(report: &ScanResult) -> Vec<(&str, Status)> {
    report
        .diagnostics
        .iter()
        .map(|finding| (finding.rule_code.as_str(), finding.status))
        .collect()
}

#[test]
fn valid_astro_constructs_and_public_assets() {
    let scan = fixture("astro-valid");
    assert_eq!(scan.summary.routes, 3, "{:#?}", scan.routes);
    assert!(scan.diagnostics.is_empty(), "{:#?}", scan.diagnostics);
    assert!(scan.links.iter().any(|link| link.kind == LinkKind::Asset));
    assert!(
        scan.links
            .iter()
            .any(|link| link.kind == LinkKind::Fragment)
    );
    assert_eq!(scan.graph.reachable_routes, 2);
    assert_eq!(scan.graph.edges.len(), 2);
}

#[test]
fn footer_diagnostic_is_grounded_and_stable() {
    let scan = fixture("astro-broken-links");
    assert_eq!(findings(&scan), vec![("RG001", Status::Confirmed)]);
    assert_eq!(
        scan.diagnostics[0].source_location.file,
        "src/components/Footer.astro"
    );
    assert_eq!(scan.diagnostics[0].source_location.line, Some(2));
    assert_eq!(
        scan.diagnostics[0].evidence[0].target.as_deref(),
        Some("/missing")
    );
    assert_eq!(
        scan.diagnostics[0].id,
        fixture("astro-broken-links").diagnostics[0].id
    );
    insta::assert_json_snapshot!(scan.diagnostics);
}

#[test]
fn dynamic_routes_and_literal_prerendered_paths() {
    let scan = fixture("astro-dynamic");
    assert_eq!(
        findings(&scan),
        vec![("RG002", Status::Unresolved), ("RG002", Status::Unresolved)]
    );
    assert!(
        scan.routes
            .iter()
            .any(|route| route.path == "/archive/[...page]")
    );
    assert!(
        scan.links
            .iter()
            .any(
                |link| link.normalized_destination.as_deref() == Some("/known/caf%C3%A9")
                    && link.resolution == Resolution::Matched
            )
    );
}

#[test]
fn sitemap_missing_stale_and_exclusions() {
    let scan = fixture("astro-sitemap");
    assert_eq!(scan.sitemap.status, SitemapStatus::Compared);
    assert_eq!(
        (
            scan.sitemap.missing,
            scan.sitemap.stale,
            scan.sitemap.unresolved
        ),
        (1, 1, 0)
    );
    assert_eq!(
        findings(&scan),
        vec![("RG003", Status::Confirmed), ("RG004", Status::Confirmed)]
    );
}

#[test]
fn owns_links_only_on_routes_that_render_the_component() {
    let scan = fixture("astro-components");
    assert!(scan.diagnostics.is_empty(), "{:#?}", scan.diagnostics);
    assert_eq!(scan.graph.reachable_routes, 3);
    assert_eq!(scan.graph.edges.len(), 2);
    assert!(
        scan.graph
            .edges
            .iter()
            .all(|edge| edge.from == "src/pages/index.astro")
    );
    assert_eq!(
        scan.graph.edges[0].sources[0].file,
        "src/components/Nav.astro"
    );
}

#[test]
fn unsupported_syntax_has_evidence_and_no_partial_links() {
    let scan = fixture("astro-edge-cases/invalid-syntax");
    assert_eq!(findings(&scan), vec![("RG008", Status::Unresolved)]);
    assert!(scan.links.is_empty());
    assert!(!scan.summary.source_analysis_complete);
}

#[test]
fn external_urls_are_ignored_and_invalid_local_urls_are_reported() {
    let scan = fixture("astro-edge-cases/external");
    assert_eq!(findings(&scan), vec![("RG007", Status::Confirmed)]);
    assert_eq!(
        scan.links
            .iter()
            .filter(|link| link.kind == LinkKind::External)
            .count(),
        4
    );
}

#[test]
fn rejects_traversal_and_outside_absolute_paths() {
    let workspace = Workspace::new(fixtures()).unwrap();
    assert!(matches!(
        scan(&workspace, "..", &ScanOptions::default()),
        Err(ScanError::Unauthorized)
    ));
    let outside = tempfile::tempdir().unwrap();
    assert!(matches!(
        scan(&workspace, outside.path(), &ScanOptions::default()),
        Err(ScanError::Unauthorized)
    ));
    let options = ScanOptions {
        sitemap_path: Some("../sitemap.xml".into()),
        ..ScanOptions::default()
    };
    assert!(matches!(
        scan(&workspace, "astro-valid", &options),
        Err(ScanError::Unauthorized)
    ));
}

#[test]
fn detects_duplicate_routes_with_both_source_files() {
    let scan = fixture("astro-edge-cases/duplicate");
    let duplicate = scan
        .diagnostics
        .iter()
        .find(|finding| finding.rule_code == "RG006")
        .unwrap();
    assert_eq!(duplicate.status, Status::Confirmed);
    assert_eq!(
        duplicate.evidence[0].related_locations[0].file,
        "src/pages/about/index.astro"
    );
}

#[test]
fn malformed_sitemap_does_not_generate_comparison_findings() {
    let scan = fixture("astro-edge-cases/malformed-sitemap");
    assert_eq!(findings(&scan), vec![("RG008", Status::Unresolved)]);
    assert_eq!(scan.sitemap.status, SitemapStatus::Unavailable);
}

#[test]
fn astro_config_site_trailing_slash_and_base() {
    let scan = fixture("astro-edge-cases/base");
    assert_eq!(scan.project.base_path, "/docs");
    assert_eq!(scan.routes[0].path, "/docs/about/");
    assert_eq!(scan.routes[1].path, "/docs/");
    assert_eq!(
        scan.links[0].normalized_destination.as_deref(),
        Some("/docs/about")
    );
    assert_eq!(scan.links[0].fragment.as_deref(), Some("team"));
    assert_eq!(scan.links[0].query.as_deref(), Some("source=[redacted]"));
    assert_eq!(scan.graph.edges[0].sources.len(), 2);
    assert_eq!(findings(&scan), vec![("RG001", Status::Confirmed)]);
}

#[test]
fn reports_are_deterministic_outside_timing_metadata() {
    let stable_json = || {
        let mut result = serde_json::to_value(fixture("astro-dynamic")).unwrap();
        result.as_object_mut().unwrap().remove("metadata");
        result
    };
    assert_eq!(stable_json(), stable_json());
}

#[test]
fn default_gitignore_and_file_budgets_are_observable() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path();
    std::fs::create_dir_all(path.join("src/pages")).unwrap();
    std::fs::write(
        path.join("package.json"),
        r#"{"dependencies":{"astro":"*"} }"#,
    )
    .unwrap();
    std::fs::write(
        path.join("src/pages/index.astro"),
        r#"<a href="/missing">Missing</a>"#,
    )
    .unwrap();
    std::fs::write(path.join("src/pages/secret.astro"), "<p>hidden</p>").unwrap();
    std::fs::write(path.join(".gitignore"), "src/pages/secret.astro\n").unwrap();
    let workspace = Workspace::new(path).unwrap();
    let result = scan(&workspace, ".", &ScanOptions::default()).unwrap();
    assert_eq!(result.routes.len(), 1);
    std::fs::write(path.join("routeguard.toml"), "[scan]\nmax_files=1").unwrap();
    let limited = scan(&workspace, ".", &ScanOptions::default()).unwrap();
    assert!(limited.discovery.limit_reached);
    assert!(!limited.summary.route_inventory_complete);
    assert!(!limited.diagnostics.iter().any(|d| d.rule_code == "RG001"));
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_to_sibling_projects_and_sitemap_files() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("sitemap.xml"), "<urlset/>").unwrap();
    std::fs::write(
        root.path().join("package.json"),
        r#"{"dependencies":{"astro":"*"} }"#,
    )
    .unwrap();
    symlink(outside.path(), root.path().join("escape")).unwrap();
    assert!(matches!(
        Workspace::new(root.path()).unwrap().project("escape"),
        Err(ScanError::Unauthorized)
    ));
    let options = ScanOptions {
        sitemap_path: Some("escape/sitemap.xml".into()),
        ..ScanOptions::default()
    };
    assert!(matches!(
        scan(&Workspace::new(root.path()).unwrap(), ".", &options),
        Err(ScanError::Unauthorized)
    ));
}

#[test]
fn server_output_does_not_claim_exhaustive_dynamic_paths() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path();
    std::fs::create_dir_all(path.join("src/pages/blog")).unwrap();
    std::fs::write(
        path.join("astro.config.mjs"),
        "export default { output: 'server' };",
    )
    .unwrap();
    std::fs::write(
        path.join("src/pages/index.astro"),
        r#"<a href="/blog/runtime">Runtime</a>"#,
    )
    .unwrap();
    std::fs::write(path.join("src/pages/blog/[slug].astro"), "---\nexport function getStaticPaths() { return [{ params: { slug: 'known' } }]; }\n---\n<p>Article</p>").unwrap();
    let result = scan(&Workspace::new(path).unwrap(), ".", &ScanOptions::default()).unwrap();
    assert_eq!(result.links[0].resolution, Resolution::Unresolved);
    assert!(
        result
            .routes
            .iter()
            .find_map(|route| route.pattern.as_ref())
            .is_some_and(|pattern| !pattern.exhaustive)
    );
}

#[test]
fn endpoint_precedence_and_ambiguous_relative_links() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path();
    std::fs::create_dir_all(path.join("src/pages/nested")).unwrap();
    std::fs::write(
        path.join("package.json"),
        r#"{"dependencies":{"astro":"*"} }"#,
    )
    .unwrap();
    std::fs::write(
        path.join("src/pages/index.astro"),
        r#"<a href="/feed">Feed</a><a href="/nested">Nested</a>"#,
    )
    .unwrap();
    std::fs::write(path.join("src/pages/feed.astro"), "<p>Feed</p>").unwrap();
    std::fs::write(
        path.join("src/pages/feed.ts"),
        "export const GET = () => new Response('feed');",
    )
    .unwrap();
    std::fs::write(
        path.join("src/pages/nested/index.astro"),
        r#"<a href="sibling">Sibling</a>"#,
    )
    .unwrap();
    let result = scan(&Workspace::new(path).unwrap(), ".", &ScanOptions::default()).unwrap();
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|item| item.rule_code == "RG006")
    );
    assert!(
        result
            .links
            .iter()
            .any(|link| link.target_route.as_deref() == Some("src/pages/feed.ts"))
    );
    assert!(
        result.links.iter().any(
            |link| link.kind == LinkKind::Relative && link.resolution == Resolution::Unresolved
        )
    );
}

#[test]
fn cancellation_stops_scanning() {
    let work = Workspace::new(fixtures()).unwrap();
    let calls = std::cell::Cell::new(0);
    let result =
        routeguard_core::scan_with_cancel(&work, "astro-valid", &ScanOptions::default(), &|| {
            calls.set(calls.get() + 1);
            calls.get() > 3
        });
    assert!(matches!(result, Err(ScanError::Cancelled)));
}
