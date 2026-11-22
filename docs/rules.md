# Diagnostic rules

| Code | Condition | Severity and status |
| --- | --- | --- |
| RG001 | Static internal URL lacks a known route, public file or possibly matching dynamic pattern | Error, confirmed |
| RG002 | A destination needs runtime data, an owning page, fuller route evidence or a collision decision | Info, unresolved |
| RG003 | An inventoried static page is missing from the configured, readable sitemap and has no exclusion | Warning, confirmed |
| RG004 | A local sitemap URL is absent from the route inventory, or the available inventory cannot settle its status | Warning, confirmed, or info, unresolved |
| RG005 | A non-home static page has zero observed incoming edges from other routes | Info, potential |
| RG006 | Multiple source files of equivalent route precedence produce a normalized destination | Error, confirmed |
| RG007 | An extracted destination fails URL normalization | Warning, confirmed |
| RG008 | File discovery, configuration, syntax support or parsing left part of the source analysis incomplete | Warning, unresolved |

A link only produces a graph edge when both the destination and owning route are supported by the source evidence. Self-edges do not count as incoming navigation from another page. The graph tracks directed reachability and weakly connected components independently of RG005.

The CLI failure threshold considers only confirmed findings. Suggested fixes identify what to inspect and which file to review. RouteGuard reads project files without editing them.
