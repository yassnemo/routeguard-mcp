# Report schema

The JSON report is a serialized `routeguard_core::models::ScanResult`. `schemars::schema_for!(routeguard_core::ScanResult)` returns its JSON Schema. The current schema version is `metadata.schema_version = 1`.

| Section | Contents |
| --- | --- |
| `project` | Framework, display name, effective deployment base and trailing-slash policy |
| `metadata` | Schema version, durations, completeness notes, configured MCP page limit |
| `discovery` | Discovered and read file counts, errors, oversized source files, budget flag |
| `files` | Project-relative paths, file roles, file sizes |
| `routes` | Stable source-file IDs, normalized paths, route kinds and optional pattern records |
| `links` | Destination classification, resolution, source span, parser, owner, and matched route |
| `graph` | Directed degrees, root reachability, weak components, edge provenance |
| `sitemap` | Comparison state and counts, including unresolved locations |
| `diagnostics` | Rule ID, certainty, severity, evidence and suggested action |

File paths use forward slashes. Source offsets are zero-based byte indices with an exclusive end. Line and byte-column values are one-based. File-level evidence uses null for unavailable positions. URL keys percent-encode segments and normalize a trailing slash for comparison. Query values are redacted. Absolute external URLs and non-web destinations have no exported raw destination.

Diagnostics are sorted by source location, rule code and ID. IDs are the rule code and an FNV-1a digest over length-prefixed source path, offset, target and rule basis fields. Moving an occurrence to another offset can change its ID. A rescan removes findings that no longer apply. Durations and stage timings vary by run.

Evidence records hold an observed fact and an analysis result or unresolved assumption. Suggested fixes carry their own affected file, action, evidence and confidence category.
