use crate::{
    output::{PAGE_BYTES, envelope, page, result},
    server::Server,
};
use rmcp::{
    RoleServer, ServerHandler,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ErrorData},
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use routeguard_core::{ScanOptions, config::FrameworkSelection};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeSet, path::PathBuf};

fn current_project() -> String {
    ".".into()
}

macro_rules! input {
    ($name:ident { $($(#[$attr:meta])* $field:ident: $type:ty),* $(,)? }) => {
        #[derive(Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        struct $name {
            /// Directory beneath the server-authorized root. Defaults to that root.
            #[serde(default = "current_project")]
            project_path: String,
            $($(#[$attr])* $field: $type,)*
        }
    };
}

input!(ScanInput {
    #[serde(default)]
    framework: Option<FrameworkSelection>,
    include_sitemap: Option<bool>,
    #[serde(default)]
    offset: usize,
});
input!(NavigationInput {
    include_potential: Option<bool>,
    #[serde(default)]
    offset: usize,
});
input!(SitemapInput {
    sitemap_path: Option<PathBuf>,
    #[serde(default)]
    offset: usize,
});
input!(GraphInput {
    #[serde(default)]
    include_edges: bool,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    edge_offset: usize,
});
input!(FixesInput {
    #[serde(default)]
    diagnostic_ids: Vec<String>,
    #[serde(default)]
    offset: usize,
});
input!(SummaryInput {});

type Context = RequestContext<RoleServer>;
type ToolResult = Result<CallToolResult, ErrorData>;

#[tool_handler(
    name = "routeguard",
    version = "0.1.0",
    instructions = "Scan local Astro routes and navigation within the authorized workspace. Tool calls are read-only."
)]
impl ServerHandler for Server {}

#[tool_router]
impl Server {
    #[tool(
        description = "Scan an Astro project and return summary, evidence and a page of diagnostics."
    )]
    async fn scan_project(
        &self,
        Parameters(input): Parameters<ScanInput>,
        ctx: Context,
    ) -> ToolResult {
        let scan = self
            .scan(
                input.project_path,
                ScanOptions {
                    framework: input.framework,
                    include_sitemap: input.include_sitemap,
                    ..ScanOptions::default()
                },
                &ctx,
            )
            .await?;
        let mut output = envelope(&scan);
        output["diagnostics"] = page(
            &scan.diagnostics,
            scan.diagnostics.len(),
            input.offset,
            scan.metadata.response_limit,
            PAGE_BYTES,
            |item| json!(item),
        );
        output["sitemap"] = json!(scan.sitemap);
        result(output)
    }

    #[tool(
        description = "Check internal destinations and return confirmed, potential and unresolved findings."
    )]
    async fn check_navigation(
        &self,
        Parameters(input): Parameters<NavigationInput>,
        ctx: Context,
    ) -> ToolResult {
        let scan = self
            .scan(
                input.project_path,
                ScanOptions {
                    include_sitemap: Some(false),
                    include_potential: input.include_potential,
                    ..ScanOptions::default()
                },
                &ctx,
            )
            .await?;
        let mut output = envelope(&scan);
        let links: Vec<_> = scan
            .diagnostics
            .iter()
            .filter(|finding| {
                matches!(
                    finding.rule_code.as_str(),
                    "RG001" | "RG002" | "RG005" | "RG007" | "RG008"
                )
            })
            .collect();
        let mut navigation = page(
            &links,
            links.len(),
            input.offset,
            scan.metadata.response_limit,
            PAGE_BYTES,
            |item| json!(item),
        );
        let items = navigation
            .as_object_mut()
            .and_then(|page| page.remove("items"))
            .unwrap_or_default();
        let mut groups = std::collections::BTreeMap::from([
            ("confirmed", Vec::new()),
            ("potential", Vec::new()),
            ("unresolved", Vec::new()),
        ]);
        if let serde_json::Value::Array(items) = items {
            for item in items {
                if let Some(group) = item["status"]
                    .as_str()
                    .and_then(|status| groups.get_mut(status))
                {
                    group.push(item);
                }
            }
        }
        navigation["confirmed"] = json!(groups["confirmed"]);
        navigation["potential"] = json!(groups["potential"]);
        navigation["unresolved"] = json!(groups["unresolved"]);
        output["navigation"] = navigation;
        result(output)
    }

    #[tool(
        description = "Compare a configured or explicitly selected local sitemap with inventoried Astro routes."
    )]
    async fn compare_sitemap(
        &self,
        Parameters(input): Parameters<SitemapInput>,
        ctx: Context,
    ) -> ToolResult {
        if input
            .sitemap_path
            .as_ref()
            .is_some_and(|path| path.as_os_str().is_empty() || path.as_os_str().len() > 4_096)
        {
            return Err(ErrorData::invalid_params(
                "sitemap_path must be a bounded project-relative file path",
                None,
            ));
        }
        let scan = self
            .scan(
                input.project_path,
                ScanOptions {
                    include_sitemap: Some(true),
                    sitemap_path: input.sitemap_path,
                    ..ScanOptions::default()
                },
                &ctx,
            )
            .await?;
        let mut output = envelope(&scan);
        let findings: Vec<_> = scan
            .diagnostics
            .iter()
            .filter(|finding| {
                matches!(finding.rule_code.as_str(), "RG003" | "RG004")
                    || finding
                        .evidence
                        .iter()
                        .any(|item| item.extractor == routeguard_core::models::Extractor::Xml)
            })
            .collect();
        output["sitemap"] = json!(scan.sitemap);
        output["diagnostics"] = page(
            &findings,
            findings.len(),
            input.offset,
            scan.metadata.response_limit,
            PAGE_BYTES,
            |item| json!(item),
        );
        result(output)
    }

    #[tool(
        description = "Measure observed route reachability, list potential isolation and optionally page through route edges."
    )]
    async fn analyze_route_graph(
        &self,
        Parameters(input): Parameters<GraphInput>,
        ctx: Context,
    ) -> ToolResult {
        let scan = self
            .scan(
                input.project_path,
                ScanOptions {
                    include_sitemap: Some(false),
                    ..ScanOptions::default()
                },
                &ctx,
            )
            .await?;
        let mut output = envelope(&scan);
        output["graph"] = json!({
            "nodes": scan.graph.nodes.len(), "edges": scan.graph.edges.len(),
            "reachable_routes": scan.graph.reachable_routes, "root_routes": scan.graph.root_routes,
            "weak_components": scan.graph.weak_components, "unresolved_links": scan.graph.unresolved_links,
            "unowned_links": scan.graph.unowned_links,
        });
        let findings: Vec<_> = scan
            .diagnostics
            .iter()
            .filter(|finding| finding.rule_code == "RG005")
            .collect();
        let allocation = if input.include_edges {
            8
        } else {
            scan.metadata.response_limit
        };
        output["unlinked"] = page(
            &findings,
            findings.len(),
            input.offset,
            scan.metadata.response_limit.min(allocation),
            if input.include_edges {
                PAGE_BYTES / 2
            } else {
                PAGE_BYTES
            },
            |item| json!(item),
        );
        if input.include_edges {
            output["edges"] = page(
                &scan.graph.edges,
                scan.graph.edges.len(),
                input.edge_offset,
                scan.metadata.response_limit.min(16),
                PAGE_BYTES / 2,
                |edge| {
                    let sources: Vec<_> = edge.sources.iter().take(4).collect();
                    json!({"from": edge.from, "to": edge.to, "sources": sources, "source_count": edge.sources.len()})
                },
            );
        }
        result(output)
    }

    #[tool(description = "Rescan and return read-only suggestions for current diagnostic IDs.")]
    async fn suggest_fixes(
        &self,
        Parameters(input): Parameters<FixesInput>,
        ctx: Context,
    ) -> ToolResult {
        if input.diagnostic_ids.len() > 100
            || input.diagnostic_ids.iter().any(|id| {
                id.len() > 40 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(ErrorData::invalid_params(
                "Supply at most 100 RouteGuard diagnostic IDs",
                None,
            ));
        }
        let scan = self
            .scan(input.project_path, ScanOptions::default(), &ctx)
            .await?;
        let mut output = envelope(&scan);
        let mut requested: BTreeSet<_> = input.diagnostic_ids.iter().map(String::as_str).collect();
        let findings: Vec<_> = scan
            .diagnostics
            .iter()
            .filter(|finding| {
                input.diagnostic_ids.is_empty() || requested.remove(finding.id.as_str())
            })
            .collect();
        output["findings"] = page(
            &findings,
            findings.len(),
            input.offset,
            scan.metadata.response_limit,
            PAGE_BYTES,
            |item| json!(item),
        );
        output["unknown_or_resolved_ids"] = json!(requested);
        result(output)
    }

    #[tool(
        description = "Return scan counts grouped by diagnostic severity and certainty, with completeness and timing."
    )]
    async fn get_scan_summary(
        &self,
        Parameters(input): Parameters<SummaryInput>,
        ctx: Context,
    ) -> ToolResult {
        let scan = self
            .scan(input.project_path, ScanOptions::default(), &ctx)
            .await?;
        result(envelope(&scan))
    }
}
