# RouteGuard 0.1.0 validation on Windows

The optimized `x86_64-pc-windows-gnu` build ran on Windows 11 Pro 10.0.26200 with Rust 1.100.0 and MinGW-w64 GCC 16.2.0. The machine had an Intel Core i5-7200U with four logical CPUs and 7.9 GiB RAM.

## Fixture accuracy

The release evaluator matched all 12 findings in the [ground-truth dataset](../ground_truth/astro.json). Each match uses rule code, certainty, source file and an exact source line when annotated.

| Status | True positives | False positives | False negatives | Precision | Recall | F1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Confirmed | 6 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| Potential | 2 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| Unresolved | 4 | 0 | 0 | 1.000 | 1.000 | 1.000 |

The CLI and MCP returned RG001 for `/missing` at `src/components/Footer.astro:2:6`, with ID `RG001-151b01135abbd0c5`. The parser smoke test on Astro's upstream basics example inventoried one route and four links with no findings. [Upstream source tree](https://api.github.com/repos/withastro/astro/git/trees/901dad168ee6eaf1d18df11a27e32ec4e92d581a?recursive=1)

## Scan performance

Each generated fixture contains one shared navigation component and a linked chain that visits every page. Each size ran in a separate optimized evaluator process with one warm-up followed by five measured scans. Timings exclude fixture generation and include elapsed filesystem and parser work. Peak memory is the largest Windows process peak-working-set reading observed before exit. It includes evaluator overhead.

| Routes | Median total (ms) | Parsing (ms) | Graph (ms) | Rules (ms) | Peak working set (MiB) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 31.554 | 28.117 | 0.209 | 0.012 | 6.39 |
| 500 | 278.990 | 268.766 | 1.682 | 0.110 | 8.85 |
| 1,500 | 749.136 | 723.794 | 5.757 | 0.401 | 13.67 |

Reproduce the timings with `target/release/routeguard-eval.exe benchmark --routes 50`, then repeat with `500` and `1500`.

## Release checks

Formatting, strict Clippy, all 28 Windows tests, Rustdoc, the release build, dependency advisories and licenses, and GitHub workflow linting passed. MCP Inspector discovered all six tools and invoked the fixture scan. A Windows junction to a sibling directory was rejected when selected as a sitemap source.

The Windows GNU ZIP was extracted and its executable passed the valid Astro fixture scan. Its SHA-256 was `200b062fda6ed7299db32c8eb5dc88c55660ca96b2388423f6e49f08334cb774`.

The GitHub Actions matrix also passed on native Windows MSVC, Linux x64, macOS Intel, and macOS Apple silicon. [GitHub Actions run](https://github.com/yassnemo/routeguard-mcp/actions/runs/45049448405)
