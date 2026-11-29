# Development

Install stable Rust with `rustfmt` and `clippy` and a working native C compiler. On Windows the default Rust toolchain uses MSVC Build Tools. A Windows GNU toolchain with MinGW-w64 GCC can also build RouteGuard.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --workspace --release
cargo deny --locked check
cargo doc --locked --workspace --no-deps
cargo run --locked -p routeguard-eval -- evaluate
cargo run --locked --release -p routeguard-eval -- benchmark
```

## Configuration precedence

The CLI scan argument or MCP project input chooses the directory containing `routeguard.toml`. In that file, `project.root` can narrow the scan to a child directory. It is also the base for inventory, exclusions and sitemap paths. CLI `--framework`, `--sitemap`, `--no-sitemap`, and `--no-potential` and their MCP equivalents take precedence over TOML. Literal Astro settings apply for framework-specific defaults including base and slash style. CLI output and failure thresholds are process flags.

## Fixture evaluation

Ground truth is in [astro.json](../evaluations/ground_truth/astro.json). Matching consumes one finding per annotation using rule code, status, file and optionally line, with exact lines matched first. Unmatched emitted findings are false positives and unmatched annotations are false negatives. Precision, recall and F1 are reported separately for confirmed, potential and unresolved findings. Undefined ratios are null. Fixture scores measure this dataset only.

The benchmark generates 50, 500 and 1,500 route projects with local links and a shared Astro component. Each size gets a warm-up followed by five measured scans by default. The release runner reports median elapsed stage durations in microseconds. Core timing covers discovery, parsing, normalization, resolution, sitemap parsing, graph construction and rules. Serialization is traced at the transport boundary with `RUST_LOG=routeguard_cli=debug,routeguard_mcp=debug`. See the [recorded Windows benchmark](../evaluations/reports/windows-x86_64.md).

## Packages

CI tests and builds on the OS and architecture in each matrix entry. Dispatch the Release packages workflow on a version tag to validate, package, and checksum the archives. The workflow reruns the CLI and MCP stdio integration tests against each unpacked executable. It publishes only when dispatched with its `publish` input enabled. Dry-run packaging locally with `scripts/package.ps1` after building the selected target. To verify the extracted binary, set `ROUTEGUARD_TEST_BINARY` to its absolute path and run `cargo test --locked -p routeguard-cli --test stdio`.

Inspect publishable file lists with `cargo package --list -p routeguard-core`, `cargo package --list -p routeguard-mcp`, and `cargo package --list -p routeguard-cli`. Registry publication would proceed in that order.
