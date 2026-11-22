use crate::models::{Extractor, SourceLocation};

pub(crate) mod astro;
pub(crate) mod js;

pub(crate) type StaticPaths = Vec<Vec<(String, Option<String>)>>;

#[derive(Default, Debug)]
pub(crate) enum Prerender {
    #[default]
    Inherit,
    Explicit(bool),
    Unknown,
}

#[derive(Debug)]
pub(crate) struct Issue {
    pub location: SourceLocation,
    pub extractor: Extractor,
    pub kind: IssueKind,
}

impl Issue {
    pub fn file(file: &str, extractor: Extractor, kind: IssueKind) -> Self {
        Self {
            location: SourceLocation::file(file),
            extractor,
            kind,
        }
    }
}

#[derive(Debug)]
pub(crate) struct ExtractedLink {
    pub start: usize,
    pub end: usize,
    pub value: Option<String>,
    pub extractor: Extractor,
    pub render_context: bool,
}

#[derive(Default, Debug)]
pub(crate) struct Extracted {
    pub links: Vec<ExtractedLink>,
    pub renders: Vec<String>,
    pub imports: Vec<(Option<String>, String)>,
    pub issues: Vec<Issue>,
    pub static_paths: Option<StaticPaths>,
    pub prerender: Prerender,
}

impl Extracted {
    fn merge(&mut self, other: Self) {
        self.links.extend(other.links);
        self.renders.extend(other.renders);
        self.imports.extend(other.imports);
        self.issues.extend(other.issues);
        if other.static_paths.is_some() {
            self.static_paths = other.static_paths;
        }
        if !matches!(other.prerender, Prerender::Inherit) {
            self.prerender = other.prerender;
        }
    }
}

pub(crate) fn html(text: &str) -> Extracted {
    let document = scraper::Html::parse_document(text);
    let links = document
        .tree
        .nodes()
        .filter_map(|node| {
            let element = node.value().as_element()?;
            if !matches!(element.name(), "a" | "area") {
                return None;
            }
            Some(ExtractedLink {
                start: 0,
                end: 0,
                value: Some(element.attr("href")?.into()),
                extractor: Extractor::Html,
                render_context: true,
            })
        })
        .collect();
    Extracted {
        links,
        ..Extracted::default()
    }
}

/// Internal reason codes for recoverable source-analysis failures.
#[derive(Clone, Copy, Debug)]
pub(crate) enum IssueKind {
    DirectoryDepth,
    RouteSymlink,
    DiscoveryBudget,
    DiscoveryRead,
    FilteredRoutes,
    RoutingSetting,
    AstroConfigSyntax,
    AstroConfigRead,
    MultipleAstroConfigs,
    AstroBudget,
    AstroSyntax,
    RawHtml,
    TemplateExpression,
    ComponentOwnership,
    JavaScriptSyntax,
    SourceBudget,
    SourceSize,
    SourceRead,
    MarkdownLinks,
    ComponentMissing,
    LinkBudget,
    StaticPaths,
    RelationshipBudget,
    RouteLayout,
    RoutePattern,
    SitemapCancelled,
    XmlSyntax,
    XmlRoot,
    MultipleLoc,
    NestedLoc,
    XmlDepth,
    XmlBudget,
    EmptyLoc,
    InvalidLoc,
    LocScheme,
    LocOrigin,
    LocPath,
    MissingLoc,
    XmlOutsideRoot,
    XmlEntity,
    XmlUnsupportedEntity,
    XmlDocType,
    XmlIncomplete,
    SitemapRead,
}

impl IssueKind {
    pub fn description(self) -> &'static str {
        match self {
            Self::DirectoryDepth => "Discovery reached the directory depth limit",
            Self::RouteSymlink => "A route or public-asset symlink was skipped",
            Self::DiscoveryBudget => "Discovery reached the configured file or traversal limit",
            Self::DiscoveryRead => {
                "Discovery encountered unreadable entries or invalid ignore rules"
            }
            Self::FilteredRoutes => {
                "Discovery filters excluded files that could affect route resolution"
            }
            Self::RoutingSetting => "A routing-affecting Astro setting could not be evaluated",
            Self::AstroConfigSyntax => "Astro configuration is not a supported literal export",
            Self::AstroConfigRead => "Astro configuration could not be read",
            Self::MultipleAstroConfigs => "Multiple Astro configuration files were found",
            Self::AstroBudget => "Astro parsing did not complete",
            Self::AstroSyntax => "Astro syntax could not be parsed completely",
            Self::RawHtml => "Raw HTML rendering can introduce links outside static analysis",
            Self::TemplateExpression => "Template expression could not be fully analyzed",
            Self::ComponentOwnership => "Rendered component ownership could not be established",
            Self::JavaScriptSyntax => "JavaScript or TypeScript could not be parsed",
            Self::SourceBudget => "The total source or extracted link budget was reached",
            Self::SourceSize => "Source file exceeds the configured size limit",
            Self::SourceRead => "Source file could not be read as bounded UTF-8 text",
            Self::MarkdownLinks => {
                "Markdown page routes are inventoried but their links are unsupported"
            }
            Self::ComponentMissing => {
                "Rendered component is outside the discovered source inventory"
            }
            Self::LinkBudget => "The extracted link budget was reached",
            Self::StaticPaths => "Literal getStaticPaths entries could not be normalized safely",
            Self::RelationshipBudget => {
                "The component relationship or resolved link budget was reached"
            }
            Self::RouteLayout => "Route file is outside the pages directory",
            Self::RoutePattern => "Astro route filename uses an unsupported pattern",
            Self::SitemapCancelled => "Sitemap comparison was cancelled",
            Self::XmlSyntax => "Sitemap XML is malformed",
            Self::XmlRoot => "Expected one local sitemap urlset; sitemap indexes are unsupported",
            Self::MultipleLoc => "Sitemap URL contains multiple loc elements",
            Self::NestedLoc => "Sitemap loc must contain a URL as text",
            Self::XmlDepth => "Sitemap XML exceeds the depth limit",
            Self::XmlBudget => "Sitemap URL count exceeds the supported limit",
            Self::EmptyLoc => "Sitemap loc is empty",
            Self::InvalidLoc => "Sitemap loc contains an invalid URL",
            Self::LocScheme => "Sitemap loc must use HTTP or HTTPS without credentials",
            Self::LocOrigin => "Sitemap contains a different origin",
            Self::LocPath => "Sitemap loc contains an invalid URL path",
            Self::MissingLoc => "Sitemap URL is missing a nonempty loc element",
            Self::XmlOutsideRoot => "Sitemap XML contains text outside urlset",
            Self::XmlEntity => "Sitemap XML contains an invalid entity",
            Self::XmlUnsupportedEntity => "Sitemap XML contains an unsupported entity",
            Self::XmlDocType => "Sitemap XML document type declarations are unsupported",
            Self::XmlIncomplete => "Sitemap XML is incomplete",
            Self::SitemapRead => "Configured sitemap could not be read",
        }
    }
}
