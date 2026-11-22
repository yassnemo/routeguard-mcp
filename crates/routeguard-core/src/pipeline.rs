use crate::parsers::IssueKind;
use crate::{
    Workspace,
    config::FrameworkSelection,
    discovery::{self, Inventory, read},
    errors::ScanError,
    graph,
    layout::{self, Layout},
    models::*,
    parsers::{self, Issue, Prerender, StaticPaths, astro::AstroParser},
    resolution::{Resolver, destination, path_key},
    routes,
    rules::{self, RuleInput},
    sitemap,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
    time::Instant,
};

const MAX_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_LINKS: usize = 50_000;
const MAX_RENDER_VISITS: usize = 100_000;

/// Optional per-invocation overrides. File paths are relative to the effective project.
#[derive(Clone, Debug, Default)]
pub struct ScanOptions {
    pub framework: Option<FrameworkSelection>,
    pub include_sitemap: Option<bool>,
    pub sitemap_path: Option<PathBuf>,
    pub include_potential: Option<bool>,
}

#[derive(Default)]
struct Timings(BTreeMap<String, u64>);

impl Timings {
    fn stage<T>(&mut self, name: &'static str, run: impl FnOnce() -> T) -> T {
        let span = tracing::info_span!("scan_stage", stage = name);
        let start = Instant::now();
        let result = span.in_scope(run);
        let elapsed = start.elapsed().as_micros().try_into().unwrap_or(u64::MAX);
        self.0.insert(name.into(), elapsed);
        tracing::debug!(stage = name, duration_us = elapsed, "stage completed");
        result
    }
}

struct Record {
    source: SourceLocation,
    value: Option<String>,
    extractor: Extractor,
    rendered: bool,
}

#[derive(Default)]
struct Parsed {
    links: Vec<Record>,
    renders: BTreeMap<String, BTreeSet<String>>,
    dynamic: BTreeMap<String, (StaticPaths, Prerender)>,
    issues: Vec<Issue>,
}

fn import_target(file: &str, import: &str) -> Option<String> {
    if import.contains(['\\', ':']) {
        return None;
    }
    let joined = Path::new(file).parent()?.join(import);
    let mut path = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            Component::ParentDir if path.pop() => {}
            _ => return None,
        }
    }
    Some(discovery::portable(&path))
}

fn parse_sources(
    root: &Workspace,
    inventory: &mut Inventory,
    limit: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Parsed, ScanError> {
    let mut parser = AstroParser::new()?;
    let mut parsed = Parsed::default();
    let mut total_bytes = 0;
    let files: BTreeSet<_> = inventory
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    for file in &inventory.files {
        if cancelled() {
            return Err(ScanError::Cancelled);
        }
        if !matches!(
            file.kind,
            SourceKind::Page | SourceKind::Component | SourceKind::Endpoint
        ) {
            continue;
        }
        if total_bytes + file.size_bytes > MAX_SOURCE_BYTES || parsed.links.len() >= MAX_LINKS {
            parsed.issues.push(Issue::file(
                &file.path,
                Extractor::Filesystem,
                IssueKind::SourceBudget,
            ));
            break;
        }
        if file.size_bytes > limit {
            inventory.stats.oversized_files += 1;
            parsed.issues.push(Issue::file(
                &file.path,
                Extractor::Filesystem,
                IssueKind::SourceSize,
            ));
            continue;
        }
        let text = match read(
            root,
            Path::new(&file.path),
            limit.min(MAX_SOURCE_BYTES - total_bytes),
        ) {
            Ok(Some(text)) => text,
            _ => {
                inventory.stats.errors += 1;
                parsed.issues.push(Issue::file(
                    &file.path,
                    Extractor::Filesystem,
                    IssueKind::SourceRead,
                ));
                continue;
            }
        };
        inventory.stats.files_read += 1;
        total_bytes += text.len() as u64;
        let ext = Path::new(&file.path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let extracted = match ext {
            "astro" => parser.parse(&file.path, &text, cancelled)?,
            "html" => parsers::html(&text),
            "md" | "mdx" => {
                parsed.issues.push(Issue::file(
                    &file.path,
                    Extractor::Astro,
                    IssueKind::MarkdownLinks,
                ));
                continue;
            }
            _ => parsers::js::source(&file.path, &text),
        };
        parsed.issues.extend(extracted.issues);
        if let Some(paths) = extracted.static_paths {
            parsed
                .dynamic
                .insert(file.path.clone(), (paths, extracted.prerender));
        }
        for imported in extracted.renders {
            if let Some(target) =
                import_target(&file.path, &imported).filter(|path| files.contains(path.as_str()))
            {
                parsed
                    .renders
                    .entry(file.path.clone())
                    .or_default()
                    .insert(target);
            } else {
                parsed.issues.push(Issue::file(
                    &file.path,
                    Extractor::Astro,
                    IssueKind::ComponentMissing,
                ));
            }
        }
        if extracted.links.len() > MAX_LINKS - parsed.links.len() {
            parsed.issues.push(Issue::file(
                &file.path,
                Extractor::Filesystem,
                IssueKind::LinkBudget,
            ));
        }
        let positions = discovery::Positions::new(&text);
        for link in extracted
            .links
            .into_iter()
            .take(MAX_LINKS - parsed.links.len())
        {
            let source = if link.extractor == Extractor::Html {
                SourceLocation::file(&file.path)
            } else {
                positions.at(&file.path, link.start, link.end)
            };
            parsed.links.push(Record {
                source,
                value: link.value,
                extractor: link.extractor,
                rendered: link.render_context,
            });
        }
    }
    parsed
        .links
        .sort_by(|a, b| (&a.source, &a.value).cmp(&(&b.source, &b.value)));
    Ok(parsed)
}

fn normalize(
    inventory: &Inventory,
    layout: &Layout,
    parsed: &mut Parsed,
) -> (Vec<Route>, BTreeSet<String>, bool) {
    let mut complete = inventory.route_complete && layout.issues.is_empty();
    let mut routes = Vec::new();
    let mut assets = BTreeSet::new();
    for file in &inventory.files {
        if file.kind == SourceKind::Asset {
            assets.extend(routes::public_url(&file.path, layout));
            continue;
        }
        match routes::extract(file, layout) {
            Ok(Some(mut route)) => {
                if let Some(pattern) = &mut route.pattern
                    && let Some((entries, prerender)) = parsed.dynamic.remove(&route.id)
                {
                    let prerender = match prerender {
                        Prerender::Inherit => layout.prerender && layout.issues.is_empty(),
                        Prerender::Explicit(value) => value,
                        Prerender::Unknown => false,
                    };
                    if prerender {
                        if routes::known_paths(pattern, entries) {
                            route.resolution = Resolution::Matched;
                        } else {
                            parsed.issues.push(Issue::file(
                                &route.id,
                                Extractor::Oxc,
                                IssueKind::StaticPaths,
                            ));
                        }
                    }
                }
                routes.push(route);
            }
            Ok(None) => {}
            Err(issue) => {
                complete = false;
                parsed.issues.push(issue);
            }
        }
    }
    (routes, assets, complete)
}

fn ownership<'a>(
    routes: &'a [Route],
    parsed: &'a Parsed,
    cancelled: &dyn Fn() -> bool,
) -> Result<(BTreeMap<&'a str, Vec<&'a Route>>, bool), ScanError> {
    let mut out: BTreeMap<&str, Vec<&Route>> = BTreeMap::new();
    let mut visits = 0;
    for route in routes
        .iter()
        .filter(|route| matches!(route.kind, RouteKind::Static | RouteKind::Dynamic))
    {
        let mut pending = vec![route.id.as_str()];
        let mut seen = BTreeSet::new();
        while let Some(file) = pending.pop() {
            if cancelled() {
                return Err(ScanError::Cancelled);
            }
            if !seen.insert(file) {
                continue;
            }
            if visits >= MAX_RENDER_VISITS {
                return Ok((out, false));
            }
            visits += 1;
            out.entry(file).or_default().push(route);
            pending.extend(
                parsed
                    .renders
                    .get(file)
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            );
        }
    }
    Ok((out, true))
}

fn link(
    record: &Record,
    owner: Option<&Route>,
    resolver: &Resolver<'_>,
    layout: &Layout,
) -> NavigationLink {
    let owner_path = owner.and_then(|route| route.pattern.is_none().then_some(route.path.as_str()));
    let mut dest = destination(record.value.as_deref(), owner_path, layout.site.as_ref());
    if dest.kind == LinkKind::Relative
        && layout.slash == TrailingSlash::Ignore
        && let Some(path) = owner_path.filter(|path| !path.ends_with('/'))
    {
        let directory = format!("{path}/");
        let alternate = destination(
            record.value.as_deref(),
            Some(&directory),
            layout.site.as_ref(),
        );
        if alternate.key != dest.key {
            dest.key = None;
        }
    }
    let (resolution, target) = match dest.kind {
        LinkKind::Invalid => (Resolution::Invalid, None),
        LinkKind::Fragment | LinkKind::External => (Resolution::Ignored, None),
        _ => match dest.key.as_deref() {
            Some(key) => {
                let (resolution, target, asset) = resolver.lookup(key);
                if asset {
                    dest.kind = LinkKind::Asset;
                }
                (resolution, target)
            }
            None => (Resolution::Unresolved, None),
        },
    };
    NavigationLink {
        source: record.source.clone(),
        raw_destination: dest.raw,
        normalized_destination: dest.key,
        query: dest.query,
        fragment: dest.fragment,
        kind: dest.kind,
        resolution,
        owning_route: owner.map(|route| route.id.clone()),
        target_route: target.map(str::to_owned),
        extractor: record.extractor,
    }
}

fn resolve(
    parsed: &Parsed,
    routes: &[Route],
    resolver: &Resolver<'_>,
    layout: &Layout,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<NavigationLink>, bool), ScanError> {
    let (owners, complete) = ownership(routes, parsed, cancelled)?;
    let mut links = Vec::new();
    for record in &parsed.links {
        if cancelled() {
            return Err(ScanError::Cancelled);
        }
        let owners = record
            .rendered
            .then(|| owners.get(record.source.file.as_str()))
            .flatten();
        let count = owners.map_or(1, Vec::len);
        if links.len() + count > MAX_LINKS {
            return Ok((links, false));
        }
        if let Some(owners) = owners {
            links.extend(
                owners
                    .iter()
                    .map(|owner| link(record, Some(owner), resolver, layout)),
            );
        } else {
            links.push(link(record, None, resolver, layout));
        }
    }
    Ok((links, complete))
}

/// Scan a project inside a trusted workspace.
pub fn scan(
    workspace: &Workspace,
    project: impl AsRef<Path>,
    options: &ScanOptions,
) -> Result<ScanResult, ScanError> {
    scan_with_cancel(workspace, project, options, &|| false)
}

/// Scan a project, checking cooperative cancellation between operations.
pub fn scan_with_cancel(
    workspace: &Workspace,
    project: impl AsRef<Path>,
    options: &ScanOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<ScanResult, ScanError> {
    if cancelled() {
        return Err(ScanError::Cancelled);
    }
    let started = Instant::now();
    let mut timings = Timings::default();
    let (root, config, layout, mut inventory) = timings.stage("discovery", || {
        let requested = workspace.open_project(project.as_ref())?;
        let config = discovery::config(&requested)?;
        let root = requested.open_project(&config.project.root)?;
        let layout = layout::load(&root, &config, options.framework)?;
        let inventory = discovery::discover(
            &root,
            &layout.pages,
            &layout.public,
            &config.scan,
            cancelled,
        )?;
        Ok::<_, ScanError>((root, config, layout, inventory))
    })?;
    let limit = config.scan.max_file_size_kb * 1024;
    let mut parsed = timings.stage("parsing", || {
        parse_sources(&root, &mut inventory, limit, cancelled)
    })?;
    let (mut routes, assets, route_complete) = timings.stage("normalization", || {
        normalize(&inventory, &layout, &mut parsed)
    });
    let mut sitemap = timings.stage("sitemap_parsing", || {
        sitemap::load(
            &root,
            options
                .sitemap_path
                .as_deref()
                .unwrap_or(&config.sitemap.path),
            options.include_sitemap.unwrap_or(config.sitemap.enabled),
            limit,
            &layout,
            cancelled,
        )
    })?;
    let resolver = Resolver::new(&routes, assets, route_complete);
    let (mut links, relationships_complete) = timings.stage("route_resolution", || {
        resolve(&parsed, &routes, &resolver, &layout, cancelled)
    })?;
    if !relationships_complete {
        parsed.issues.push(Issue::file(
            ".",
            Extractor::Graph,
            IssueKind::RelationshipBudget,
        ));
    }
    if cancelled() {
        return Err(ScanError::Cancelled);
    }
    let root_path = &layout.base;
    let exclusions = config
        .sitemap
        .exclude_routes
        .iter()
        .filter_map(|route| path_key(route))
        .collect();
    let mut issues = inventory.issues;
    issues.extend(layout.issues);
    issues.extend(parsed.issues);
    let mut graph = timings.stage("graph_construction", || {
        graph::build(&routes, &links, root_path)
    });
    let diagnostics = timings.stage("rule_evaluation", || {
        rules::evaluate(
            RuleInput {
                routes: &routes,
                links: &links,
                graph: &graph,
                root: root_path,
                resolver: &resolver,
                issues: &issues,
                sitemap_exclusions: &exclusions,
                include_potential: options
                    .include_potential
                    .unwrap_or(config.diagnostics.include_potential),
            },
            &mut sitemap,
        )
    });
    if cancelled() {
        return Err(ScanError::Cancelled);
    }
    if !config.routes.include_dynamic {
        let dynamic: BTreeSet<_> = routes
            .iter()
            .filter(|route| route.pattern.is_some())
            .map(|route| route.id.clone())
            .collect();
        routes.retain(|route| !dynamic.contains(&route.id));
        for link in &mut links {
            if link
                .owning_route
                .as_ref()
                .is_some_and(|id| dynamic.contains(id))
            {
                link.owning_route = None;
            }
            if link
                .target_route
                .as_ref()
                .is_some_and(|id| dynamic.contains(id))
            {
                link.target_route = None;
            }
        }
        graph = graph::build(&routes, &links, root_path);
    }
    let source_complete =
        issues.is_empty() && graph.unresolved_links == 0 && graph.unowned_links == 0;
    let mut notes = BTreeSet::new();
    if !route_complete {
        notes.insert("The route inventory is incomplete; absent destinations are unresolved.");
    }
    if !issues.is_empty() {
        notes.insert("Some source files or constructs could not be fully analyzed.");
    }
    if graph.unresolved_links > 0 {
        notes.insert("Some links have no definite destination.");
    }
    if graph.unowned_links > 0 {
        notes.insert("Some links could not be assigned to a rendered route.");
    }
    if !config.routes.include_dynamic {
        notes.insert(
            "Dynamic routes were used for resolution and omitted from the exported inventory.",
        );
    }
    let mut summary = ScanSummary {
        files: inventory.files.len(),
        routes: routes.len(),
        links: links.len(),
        diagnostics: diagnostics.len(),
        route_inventory_complete: route_complete,
        source_analysis_complete: source_complete,
        ..ScanSummary::default()
    };
    for diagnostic in &diagnostics {
        *summary.by_status.entry(diagnostic.status).or_default() += 1;
        *summary.by_severity.entry(diagnostic.severity).or_default() += 1;
    }
    let project = ProjectMetadata {
        name: root.name(),
        framework: Framework::Astro,
        base_path: layout.base,
        trailing_slash: layout.slash,
    };
    Ok(ScanResult {
        project,
        summary,
        discovery: inventory.stats,
        files: inventory.files,
        routes,
        links,
        graph,
        sitemap: sitemap.summary,
        diagnostics,
        metadata: ScanMetadata {
            schema_version: 1,
            duration_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
            stage_us: timings.0,
            completeness_notes: notes.into_iter().map(str::to_owned).collect(),
            response_limit: config.diagnostics.max_results,
        },
    })
}
