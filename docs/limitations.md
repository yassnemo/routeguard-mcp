# Analysis limitations

- Astro is the supported framework. Auto-detection uses an Astro config filename or a package manifest dependency. Astro configuration is read as literal syntax. Imports, integration hooks, redirects, i18n, middleware rewrites, and runtime configuration can introduce routes outside the inventory.
- Dynamic routes are represented as patterns. RouteGuard can validate an explicit array of literal `getStaticPaths` params. Runtime data, arbitrary expressions, and `paginate()` results remain unresolved. Relative destinations inside dynamic pages lack a concrete base URL.
- Direct default-imported Astro components can contribute graph edges when a page renders them. JSX links and recognized navigation arrays can be extracted as references. Alias imports, hydrated component execution, data-driven references and arbitrary Astro expressions can leave ownership unresolved. Markdown/MDX analysis is limited to route paths.
- HTML extraction reports file-level positions. Fragment identifiers are retained for future validation. Link checks use URL keys and recognize tracked public files. Your deployment may add redirects, serve generated assets, or use different prerendered URL behavior.
- The sitemap comparison accepts one local XML `urlset`. Sitemap indexes, external sitemap fetching and integration-generated routes are outside the analysis scope.
- Graph-derived findings are potential. A route can have zero observed incoming links and still be reachable through a form, redirect, CMS menu or runtime code.
- Source, traversal, depth and response budgets protect local scans. Exclusions that hide route inventory produce incomplete-source evidence. Source files can change during a scan, so run against a stable checkout for reproducible CI output.
