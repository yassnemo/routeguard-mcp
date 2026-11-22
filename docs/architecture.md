# Architecture

`routeguard-core` owns analysis, `routeguard-cli` owns process arguments and output, and `routeguard-mcp` adapts the same reports to MCP. The evaluation crate creates temporary benchmark fixtures and scores annotated cases.

```mermaid
flowchart LR
  CLI --> Scan
  MCP --> Scan
  Scan --> Discovery
  Discovery --> Extraction
  Extraction --> Normalization
  Normalization --> Resolution
  Resolution --> Graph
  Resolution --> Rules
  Graph --> Rules
  Sitemap --> Rules
  Rules --> Report
```

1. Discovery opens a trusted directory capability, loads RouteGuard and Astro settings, applies bounded ignore rules, then inventories project-relative files.
2. Tree-sitter recognizes Astro tags, attributes and frontmatter. Oxc parses JavaScript and TypeScript, JSX, embedded expressions and limited configuration. Scraper handles HTML. quick-xml validates and extracts local sitemap locations.
3. The Astro adapter derives route records from the configured pages directory and validates patterns. A resolver indexes concrete destinations and public files. A limited pattern lookup preserves uncertainty for paths whose generation cannot be evaluated.
4. Petgraph builds the directed graph. Astro import-and-render evidence is followed transitively with cycle and work limits. Edges retain the source locations of observed links.
5. Rules consume the normalized report and parser issue codes. Sorting and stable IDs happen before transport-specific output.
6. CLI emits a full report. MCP sends a summary and byte-limited, paginated findings. Both entry points serialize report data without opening additional source files.

`Workspace` uses capability-relative filesystem operations. MCP fixes are recomputed from a fresh scan. No server storage or remote endpoint is required. The public `ScanStore` interface gives programs an optional boundary for recording a scan and associating a revision.
