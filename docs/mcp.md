# MCP stdio

Start the compiled executable with `mcp --root <absolute workspace>`. The process serves six tools with JSON Schema inputs. The root defaults to the server's working directory when omitted. An input `project_path` of `.` means the trusted root. A relative project directory is resolved beneath that root, and an absolute directory must also be inside it.

The examples below use the Windows fixture root and the executable produced by the release build in this checkout. Substitute your binary and workspace paths.

## Codex

Configure `config.toml` with the following entry. [Codex MCP configuration](https://developers.openai.com/codex/mcp)

```toml
[mcp_servers.routeguard]
command = 'D:\Projects\routeguard-mcp\target\release\routeguard.exe'
args = ["mcp", "--root", 'D:\Projects\routeguard-mcp\tests\fixtures']
```

## Claude Code and Cursor

Use `.mcp.json` for Claude Code or `.cursor/mcp.json` for Cursor. [Claude Code MCP configuration](https://code.claude.com/docs/en/mcp) [Cursor MCP configuration](https://cursor.com/docs/mcp)

```json
{
  "mcpServers": {
    "routeguard": {
      "type": "stdio",
      "command": "D:/Projects/routeguard-mcp/target/release/routeguard.exe",
      "args": ["mcp", "--root", "D:/Projects/routeguard-mcp/tests/fixtures"]
    }
  }
}
```

## Tool inputs

| Tool | Optional fields besides `project_path` |
| --- | --- |
| `scan_project` | `framework`, `include_sitemap`, `offset` |
| `check_navigation` | `include_potential`, `offset` |
| `compare_sitemap` | `sitemap_path`, `offset` |
| `analyze_route_graph` | `include_edges`, `offset`, `edge_offset` |
| `suggest_fixes` | `diagnostic_ids`, `offset` |
| `get_scan_summary` | None |

Responses include `structuredContent` and compatible text content. Pages expose `offset`, `total`, `returned`, `truncated`, and `next_offset`. For graph edges, pass the returned offset as `edge_offset`. Edge source counts report how many positions exist when an edge's source list is bounded. Oversized individual entries are counted explicitly. Pagination recomputes results, so offsets assume the source is unchanged between requests. Fix lookup reports IDs that are absent from the current scan.

## Inspector

The following commands use the Inspector's CLI. The app itself has no Node.js runtime dependency. [MCP Inspector CLI documentation](https://github.com/modelcontextprotocol/inspector/blob/0.21.1/README.md#cli-mode)

```powershell
$binary = (Resolve-Path ./target/release/routeguard.exe).Path
$workspace = (Resolve-Path ./tests/fixtures).Path
npx.cmd --yes @modelcontextprotocol/inspector@0.21.1 --cli $binary mcp --root $workspace --method tools/list
npx.cmd --yes @modelcontextprotocol/inspector@0.21.1 --cli $binary mcp --root $workspace --method tools/call --tool-name scan_project --tool-arg project_path=astro-broken-links
```
