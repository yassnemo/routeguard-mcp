# RouteGuard binary quick start

Download the archive for your operating system and CPU, then extract it. Windows x64 uses the `x86_64-pc-windows-msvc.zip` archive. Linux x64 uses `x86_64-unknown-linux-gnu.tar.gz`. On macOS, choose `aarch64-apple-darwin.tar.gz` for Apple silicon or `x86_64-apple-darwin.tar.gz` for Intel. [GitHub Releases](https://github.com/yassnemo/routeguard-mcp/releases)

## Scan an Astro project

Open a terminal in the extracted directory and replace the project path in the command with the directory that contains your Astro project.

### Windows PowerShell

```powershell
.\routeguard.exe --version
.\routeguard.exe scan 'C:\path\to\astro-project' --fail-on error
```

### Linux or macOS

```sh
./routeguard --version
./routeguard scan /path/to/astro-project --fail-on error
```

The scan exits with `1` when it finds a confirmed error and `2` if it cannot produce a report. Add `--format json` for machine-readable output. To compare a sitemap, copy the [example configuration](../routeguard.example.toml) to `routeguard.toml` in the project directory and set `sitemap.path` to your local XML file.

## Connect an MCP client

Configure a stdio server in your client with the absolute path to the extracted executable as its command. Pass `mcp`, `--root`, and the absolute path to your Astro project as three arguments. This JSON example uses a Windows path. On Linux or macOS, use paths such as `/home/me/routeguard/routeguard` and `/home/me/astro-project`.

```json
{
  "mcpServers": {
    "routeguard": {
      "type": "stdio",
      "command": "C:/tools/routeguard/routeguard.exe",
      "args": ["mcp", "--root", "C:/path/to/astro-project"]
    }
  }
}
```

Reload the client and call `scan_project` with `project_path` set to `.` to scan the project at the configured root. See the [client configuration examples](mcp.md) for Codex TOML, Claude Code and Cursor settings, and the six available tools.
