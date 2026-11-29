# RouteGuard 0.1.0 release checklist

RouteGuard `v0.1.0` was published on November 29, 2026, from commit `329eb9a`. [Public release](https://github.com/yassnemo/routeguard-mcp/releases/tag/v0.1.0)

- [x] Implement Astro route, navigation, and sitemap checks in the CLI and six-tool MCP server. The evaluator matched all 12 annotated fixture findings. [Rules](rules.md) [MCP tools](mcp.md) [Validation report](../evaluations/reports/windows-x86_64.md)
- [x] Bundle the linked documentation, licenses, example configuration, and quick start. The release notes link to the quick start at the release tag. [Packaging script](../scripts/package.ps1) [Binary quick start](quick-start.md)
- [x] Pass formatting, Clippy, tests, release builds, fixture evaluation, and dependency checks on the release commit. The matrix covered Windows x64 (MSVC), Linux x64, macOS Intel, and macOS Apple silicon. [Release commit CI](https://github.com/yassnemo/routeguard-mcp/actions/runs/46287739480)
- [x] Tag `v0.1.0` and pass the packaging dry run. CLI and MCP integration tests passed against all four extracted executables. All four downloaded dry-run archives matched their SHA-256 checksums. [Release dry run](https://github.com/yassnemo/routeguard-mcp/actions/runs/46288530121)
- [x] Publish `v0.1.0` and verify all four public downloads against their checksums. The downloaded Windows ZIP resolved its documentation links and returned `routeguard 0.1.0`. Its CLI scan exited with `1` and matched the `RG001` finding for `/missing` from MCP Inspector. [Publish run](https://github.com/yassnemo/routeguard-mcp/actions/runs/46290198019)
