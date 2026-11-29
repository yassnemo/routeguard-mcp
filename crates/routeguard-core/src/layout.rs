use crate::parsers::IssueKind;
use crate::{
    config::{Config, FrameworkSelection, local_relative},
    discovery::read,
    errors::ScanError,
    models::{Extractor, TrailingSlash},
    parsers::{Issue, js},
    resolution::base_path,
};
use oxc_allocator::Allocator;
use oxc_ast::ast::{Argument, Expression, ObjectPropertyKind, Statement};
use oxc_parser::Parser;
use oxc_span::SourceType;
use std::path::{Path, PathBuf};
use url::Url;

const ASTRO_CONFIGS: &[&str] = &[
    "astro.config.mjs",
    "astro.config.js",
    "astro.config.ts",
    "astro.config.mts",
    "astro.config.cjs",
    "astro.config.cts",
];

pub(crate) struct Layout {
    pub pages: PathBuf,
    pub public: PathBuf,
    pub base: String,
    pub slash: TrailingSlash,
    pub site: Option<Url>,
    pub prerender: bool,
    pub issues: Vec<Issue>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            pages: "src/pages".into(),
            public: "public".into(),
            base: "/".into(),
            slash: TrailingSlash::Ignore,
            site: None,
            prerender: true,
            issues: vec![],
        }
    }
}

fn apply_ast(layout: &mut Layout, file: &str, text: &str) -> Option<()> {
    let allocator = Allocator::default();
    let ty = SourceType::from_path(file).ok()?;
    let parsed = Parser::new(&allocator, text, ty).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let config = parsed.program.body.iter().find_map(|statement| {
        let Statement::ExportDefaultDeclaration(export) = statement else {
            return None;
        };
        match export.declaration.as_expression()?.without_parentheses() {
            Expression::ObjectExpression(object) => Some(object.as_ref()),
            Expression::CallExpression(call)
                if call.callee.get_identifier_reference()?.name == "defineConfig" =>
            {
                let [Argument::ObjectExpression(object)] = call.arguments.as_slice() else {
                    return None;
                };
                Some(object.as_ref())
            }
            _ => None,
        }
    })?;
    let mut seen = std::collections::BTreeSet::new();
    for property in &config.properties {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            return None;
        };
        if property.key.is_computed() || property.method {
            return None;
        }
        let name = property.key.static_name()?;
        let name = name.as_str()?;
        if !seen.insert(name.to_owned()) {
            return None;
        }
        let value = &property.value;
        let applied = match name {
            "base" => js::literal(value)
                .and_then(|value| base_path(&value))
                .map(|base| layout.base = base),
            "trailingSlash" => js::literal(value)
                .and_then(|value| match value.as_str() {
                    "always" => Some(TrailingSlash::Always),
                    "never" => Some(TrailingSlash::Never),
                    "ignore" => Some(TrailingSlash::Ignore),
                    _ => None,
                })
                .map(|slash| layout.slash = slash),
            "srcDir" | "publicDir" => js::literal(value)
                .map(PathBuf::from)
                .filter(|path| local_relative(path) && !path.as_os_str().is_empty())
                .map(|path| {
                    let path: PathBuf = path
                        .components()
                        .filter(|part| !matches!(part, std::path::Component::CurDir))
                        .collect();
                    if name == "srcDir" {
                        layout.pages = path.join("pages");
                    } else {
                        layout.public = path;
                    }
                }),
            "site" => js::literal(value)
                .and_then(|value| Url::parse(&value).ok())
                .filter(|site| {
                    matches!(site.scheme(), "http" | "https")
                        && site.host().is_some()
                        && site.username().is_empty()
                        && site.password().is_none()
                })
                .map(|site| layout.site = Some(site)),
            "output" => js::literal(value)
                .and_then(|mode| match mode.as_str() {
                    "static" | "hybrid" => Some(true),
                    "server" => Some(false),
                    _ => None,
                })
                .map(|prerender| layout.prerender = prerender),
            "build" if matches!(value, Expression::ObjectExpression(object) if object.properties.is_empty()) => {
                Some(())
            }
            "integrations" if matches!(value, Expression::ArrayExpression(array) if array.elements.is_empty()) => {
                Some(())
            }
            "build" | "fetchFile" | "integrations" | "i18n" | "redirects" | "root" | "vite" => None,
            _ => Some(()),
        };
        if applied.is_none() {
            layout.issues.push(Issue::file(
                file,
                Extractor::Config,
                IssueKind::RoutingSetting,
            ));
        }
    }
    Some(())
}

pub(crate) fn load(
    root: &crate::Workspace,
    config: &Config,
    framework: Option<FrameworkSelection>,
) -> Result<Layout, ScanError> {
    let mut layout = Layout::default();
    let mut has_config = false;
    let mut configs = 0;
    let limit = config.scan.max_file_size_kb * 1024;
    for &file in ASTRO_CONFIGS {
        match read(root, Path::new(file), limit) {
            Ok(Some(text)) => {
                configs += 1;
                if configs == 1 && apply_ast(&mut layout, file, &text).is_none() {
                    layout.issues.push(Issue::file(
                        file,
                        Extractor::Config,
                        IssueKind::AstroConfigSyntax,
                    ));
                }
                has_config = true;
            }
            Ok(None) => {}
            Err(_) => {
                has_config = true;
                layout.issues.push(Issue::file(
                    file,
                    Extractor::Config,
                    IssueKind::AstroConfigRead,
                ));
            }
        }
    }
    if configs > 1 {
        layout.issues.push(Issue::file(
            ".",
            Extractor::Config,
            IssueKind::MultipleAstroConfigs,
        ));
    }
    if matches!(
        framework.unwrap_or(config.project.framework),
        FrameworkSelection::Auto
    ) && !has_config
    {
        let manifest = read(root, Path::new("package.json"), limit)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        let depends_on_astro = manifest.as_ref().is_some_and(|json| {
            ["dependencies", "devDependencies", "peerDependencies"]
                .iter()
                .any(|key| json[key].get("astro").is_some())
        });
        if !depends_on_astro {
            return Err(ScanError::UnsupportedFramework);
        }
    }
    if let Some(base) = &config.project.base_path {
        layout.base = base_path(base).unwrap_or_else(|| "/".into());
    }
    if config.routes.trailing_slash != TrailingSlash::Framework {
        layout.slash = config.routes.trailing_slash;
    }
    if layout.public.as_os_str().is_empty() || layout.pages.starts_with(&layout.public) {
        return Err(ScanError::Configuration(
            "Astro publicDir overlaps the pages directory".into(),
        ));
    }
    Ok(layout)
}
