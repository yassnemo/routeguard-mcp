# RouteGuard

RouteGuard is a read-only Rust CLI and stdio MCP server for checking Astro routes, navigation, and local XML sitemaps. Both interfaces use the same deterministic analysis engine.

Download a prebuilt binary for Windows, Linux, or macOS and follow the [binary quick start](docs/quick-start.md). [GitHub Releases](https://github.com/yassnemo/routeguard-mcp/releases)

## Build and run

Use stable Rust (1.98 or later) and a native C toolchain for Tree-sitter.

```sh
cargo build --locked --release -p routeguard-cli
cargo run --locked -p routeguard-cli -- scan tests/fixtures/astro-broken-links
cargo run --locked -p routeguard-cli -- scan ./my-website --format json --fail-on error
```

The executable is `target/release/routeguard` or `target/release/routeguard.exe` on Windows. Install from the checked-out workspace with `cargo install --locked --path crates/routeguard-cli`.

Without a failure threshold, a completed scan exits with `0`. `--fail-on info|warning|error` exits with `1` when at least one confirmed diagnostic meets that severity. Configuration, I/O, or execution errors that prevent a report exit with `2`.

```text
src/components/Footer.astro:2:6  RG001 Error/Confirmed  Internal destination has no matching route. (/missing)
```

The initial checks cover missing internal destinations, unresolved links, missing and stale sitemap entries, potentially unlinked pages, route collisions, invalid URLs, and unsupported input. See [rule semantics](docs/rules.md) and [analysis limits](docs/limitations.md).

## Configuration and MCP

Copy [routeguard.example.toml](routeguard.example.toml) to `routeguard.toml` in the directory passed to `scan`. Set `sitemap.path` to a local XML file to enable comparison.

Run `routeguard mcp --root /absolute/path/to/workspace` from an MCP client. See the [stdio client configurations](docs/mcp.md) and [configuration precedence](docs/development.md).

## Tests

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo run --locked -p routeguard-eval -- evaluate
```

Licensed under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE).
