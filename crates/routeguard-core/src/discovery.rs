use crate::parsers::IssueKind;
use crate::{
    config::{Config, DiscoveryConfig, local_relative},
    errors::ScanError,
    models::{DiscoveryStats, Extractor, SourceFile, SourceKind, SourceLocation},
    parsers::Issue,
};
use cap_std::{ambient_authority, fs::Dir};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::{
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

const MAX_DEPTH: usize = 64;
const CONFIG_LIMIT: u64 = 1_048_576;

/// Canonical server-side boundary for all files used by a scan.
#[derive(Clone, Debug)]
pub struct Workspace {
    root: PathBuf,
    dir: Arc<Dir>,
}

impl Workspace {
    /// Authorize the given existing directory and its descendants.
    pub fn new(path: impl AsRef<Path>) -> Result<Self, ScanError> {
        let root = dunce::canonicalize(path).map_err(|source| ScanError::Io {
            path: "workspace".into(),
            source,
        })?;
        if !root.is_dir() {
            return Err(ScanError::NotDirectory);
        }
        let dir =
            Dir::open_ambient_dir(&root, ambient_authority()).map_err(|source| ScanError::Io {
                path: "workspace".into(),
                source,
            })?;
        Ok(Self {
            root,
            dir: Arc::new(dir),
        })
    }

    /// Resolve an absolute or workspace-relative project directory.
    pub fn project(&self, path: impl AsRef<Path>) -> Result<PathBuf, ScanError> {
        self.open_project(path.as_ref()).map(|project| project.root)
    }

    pub(crate) fn open_project(&self, path: &Path) -> Result<Self, ScanError> {
        let relative = if path.is_absolute() {
            dunce::simplified(path)
                .strip_prefix(&self.root)
                .map_err(|_| ScanError::Unauthorized)?
        } else {
            path
        };
        if !local_relative(relative) {
            return Err(ScanError::Unauthorized);
        }
        let relative = if relative.as_os_str().is_empty() {
            Path::new(".")
        } else {
            relative
        };
        // Capability-relative resolution keeps both metadata and file reads under the open directory.
        let metadata = self.dir.metadata(relative).map_err(project_error)?;
        if !metadata.is_dir() {
            return Err(ScanError::NotDirectory);
        }
        let canonical = self.dir.canonicalize(relative).map_err(project_error)?;
        let dir = self.dir.open_dir(relative).map_err(project_error)?;
        let root = self.root.join(
            canonical
                .components()
                .filter(|part| matches!(part, Component::Normal(_)))
                .collect::<PathBuf>(),
        );
        Ok(Self {
            root,
            dir: Arc::new(dir),
        })
    }

    pub(crate) fn name(&self) -> String {
        self.root
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or("workspace")
            .into()
    }
}

fn project_error(source: io::Error) -> ScanError {
    if source.kind() == io::ErrorKind::PermissionDenied {
        ScanError::Unauthorized
    } else {
        ScanError::Io {
            path: "project directory".into(),
            source,
        }
    }
}

pub(crate) fn portable(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn read(root: &Workspace, path: &Path, limit: u64) -> Result<Option<String>, ScanError> {
    if !local_relative(path) {
        return Err(ScanError::Unauthorized);
    }
    let relative = portable(path);
    let error = |source: io::Error| {
        if source.kind() == io::ErrorKind::PermissionDenied {
            ScanError::Unauthorized
        } else {
            ScanError::Io {
                path: relative.clone(),
                source,
            }
        }
    };
    let meta = match root.dir.symlink_metadata(path) {
        Ok(meta) => meta,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(error(source)),
    };
    if meta.is_symlink() {
        return Err(ScanError::Unauthorized);
    }
    if !meta.is_file() {
        return Err(error(io::Error::other("expected regular file")));
    }
    if meta.len() > limit {
        return Err(error(io::Error::other("file exceeds scan size limit")));
    }
    let file = root.dir.open(path).map_err(error)?;
    if !file.metadata().map_err(error)?.is_file() {
        return Err(error(io::Error::other("expected regular file")));
    }
    let mut content = String::new();
    file.take(limit + 1)
        .read_to_string(&mut content)
        .map_err(error)?;
    if content.len() as u64 > limit {
        return Err(error(io::Error::other("file exceeds scan size limit")));
    }
    Ok(Some(content))
}

pub(crate) fn config(root: &Workspace) -> Result<Config, ScanError> {
    match read(root, Path::new("routeguard.toml"), CONFIG_LIMIT)? {
        Some(text) => Config::parse(&text),
        None => Ok(Config::default()),
    }
}

pub(crate) struct Inventory {
    pub files: Vec<SourceFile>,
    pub issues: Vec<Issue>,
    pub stats: DiscoveryStats,
    pub route_complete: bool,
}

fn ignored_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            matches!(
                name,
                "node_modules" | "dist" | ".astro" | ".git" | "coverage" | "target" | ".cache"
            )
        })
}

pub(crate) fn kind(path: &Path, pages: &Path, public: &Path) -> Option<SourceKind> {
    let name = path.file_name()?.to_str()?;
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    if path.starts_with(public) {
        return Some(SourceKind::Asset);
    }
    if path.parent() == Some(Path::new(""))
        && (name.starts_with("astro.config.") || matches!(name, "package.json" | "routeguard.toml"))
    {
        return Some(SourceKind::Configuration);
    }
    if ext == "xml" {
        return Some(if name.starts_with("sitemap") {
            SourceKind::Sitemap
        } else {
            SourceKind::Other
        });
    }
    match ext {
        "astro" | "html" | "md" | "mdx" if path.starts_with(pages) => Some(SourceKind::Page),
        "js" | "ts" if path.starts_with(pages) && !name.ends_with(".d.ts") => {
            Some(SourceKind::Endpoint)
        }
        "astro" | "html" | "jsx" | "tsx" | "js" | "ts" | "mjs" | "mts" => {
            Some(SourceKind::Component)
        }
        "json" => Some(SourceKind::Other),
        _ => None,
    }
}

struct Walker<'a> {
    root: &'a Workspace,
    pages: &'a Path,
    public: &'a Path,
    config: &'a DiscoveryConfig,
    inventory: Inventory,
    exclusions: Gitignore,
    ignore_stack: Vec<Gitignore>,
    remaining: usize,
    filtered_routes: bool,
    cancelled: &'a dyn Fn() -> bool,
}

impl Walker<'_> {
    fn error(&mut self) {
        self.inventory.stats.errors += 1;
        self.inventory.route_complete = false;
    }

    fn affects_routes(&self, path: &Path, directory: bool) -> bool {
        directory
            && (path.starts_with(self.pages)
                || self.pages.starts_with(path)
                || path.starts_with(self.public)
                || self.public.starts_with(path))
            || matches!(
                kind(path, self.pages, self.public),
                Some(SourceKind::Page | SourceKind::Endpoint | SourceKind::Asset)
            )
    }

    fn gitignore(&mut self, directory: &Path) -> Option<Gitignore> {
        let mut builder = GitignoreBuilder::new(directory);
        let rules = match read(self.root, &directory.join(".gitignore"), CONFIG_LIMIT) {
            Ok(Some(rules)) => rules,
            Ok(None) => return None,
            Err(_) => {
                self.error();
                return None;
            }
        };
        for pattern in rules.lines() {
            if builder.add_line(None, pattern).is_err() {
                self.error();
            }
        }
        match builder.build() {
            Ok(rules) => Some(rules),
            Err(_) => {
                self.error();
                None
            }
        }
    }

    fn walk(&mut self, directory: &Path, depth: usize) -> Result<(), ScanError> {
        if (self.cancelled)() {
            return Err(ScanError::Cancelled);
        }
        if depth >= MAX_DEPTH {
            self.inventory.route_complete = false;
            self.inventory.issues.push(Issue::file(
                &portable(directory),
                Extractor::Filesystem,
                IssueKind::DirectoryDepth,
            ));
            return Ok(());
        }
        let relative = if directory.as_os_str().is_empty() {
            Path::new(".")
        } else {
            directory
        };
        let entries = match self.root.dir.read_dir(relative) {
            Ok(entries) => entries,
            Err(_) => {
                self.error();
                return Ok(());
            }
        };
        let mut sorted = Vec::new();
        for entry in entries {
            if (self.cancelled)() {
                return Err(ScanError::Cancelled);
            }
            if self.remaining == 0 {
                // Skip this directory as a unit so an OS-dependent enumeration prefix never leaks into results.
                self.inventory.stats.limit_reached = true;
                return Ok(());
            }
            self.remaining -= 1;
            match entry {
                Ok(entry) => sorted.push((entry.file_name(), entry)),
                Err(_) => self.error(),
            }
        }
        sorted.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let ignore_depth = self.ignore_stack.len();
        if self.config.respect_gitignore
            && let Some(rules) = self.gitignore(directory)
        {
            self.ignore_stack.push(rules);
        }
        for (name, entry) in sorted {
            if (self.cancelled)() {
                return Err(ScanError::Cancelled);
            }
            if self.inventory.stats.limit_reached {
                break;
            }
            let path = directory.join(&name);
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => {
                    self.error();
                    continue;
                }
            };
            if file_type.is_symlink() {
                if self.affects_routes(&path, true) {
                    self.inventory.route_complete = false;
                    self.inventory.issues.push(Issue::file(
                        &portable(&path),
                        Extractor::Filesystem,
                        IssueKind::RouteSymlink,
                    ));
                }
                continue;
            }
            let directory = file_type.is_dir();
            if directory && ignored_dir(&path) {
                continue;
            }
            let Some(name) = name.to_str() else {
                self.error();
                continue;
            };
            if name.chars().any(char::is_control) || !local_relative(&path) {
                self.error();
                continue;
            }
            let gitignore = self
                .ignore_stack
                .iter()
                .rev()
                .map(|rules| rules.matched(&path, directory))
                .find(|matched| !matched.is_none())
                .is_some_and(|matched| matched.is_ignore());
            if gitignore
                || !self.config.include_hidden && name.starts_with('.')
                || self.exclusions.matched(&path, directory).is_ignore()
            {
                self.filtered_routes |=
                    self.affects_routes(&path, directory) && !name.starts_with('.');
                continue;
            }
            if directory {
                self.walk(&path, depth + 1)?;
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let Some(kind) = kind(&path, self.pages, self.public) else {
                continue;
            };
            if self.inventory.files.len() == self.config.max_files {
                self.inventory.stats.limit_reached = true;
                break;
            }
            let size_bytes = match entry.metadata() {
                Ok(metadata) => metadata.len(),
                Err(_) => {
                    self.error();
                    continue;
                }
            };
            self.inventory.files.push(SourceFile {
                path: portable(&path),
                kind,
                size_bytes,
            });
        }
        self.ignore_stack.truncate(ignore_depth);
        Ok(())
    }
}

pub(crate) fn discover(
    root: &Workspace,
    pages: &Path,
    public: &Path,
    config: &DiscoveryConfig,
    cancelled: &dyn Fn() -> bool,
) -> Result<Inventory, ScanError> {
    let mut builder = GitignoreBuilder::new("");
    for pattern in &config.exclude.patterns {
        builder
            .add_line(None, pattern)
            .map_err(|_| ScanError::Configuration("invalid exclusion pattern".into()))?;
    }
    let exclusions = builder
        .build()
        .map_err(|_| ScanError::Configuration("invalid exclusion patterns".into()))?;
    let mut walker = Walker {
        root,
        pages,
        public,
        config,
        exclusions,
        ignore_stack: vec![],
        filtered_routes: false,
        inventory: Inventory {
            files: vec![],
            issues: vec![],
            stats: DiscoveryStats::default(),
            route_complete: true,
        },
        remaining: config.max_files.saturating_mul(20).clamp(1_000, 500_000),
        cancelled,
    };
    walker.walk(Path::new(""), 0)?;
    let mut inventory = walker.inventory;
    inventory.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    inventory.stats.files_discovered = inventory.files.len();
    if inventory.stats.limit_reached {
        inventory.route_complete = false;
        inventory.issues.push(Issue::file(
            ".",
            Extractor::Filesystem,
            IssueKind::DiscoveryBudget,
        ));
    }
    if inventory.stats.errors > 0 {
        inventory.issues.push(Issue::file(
            ".",
            Extractor::Filesystem,
            IssueKind::DiscoveryRead,
        ));
    }
    if walker.filtered_routes {
        inventory.route_complete = false;
        inventory.issues.push(Issue::file(
            ".",
            Extractor::Filesystem,
            IssueKind::FilteredRoutes,
        ));
    }
    Ok(inventory)
}

pub(crate) struct Positions {
    starts: Vec<usize>,
    len: usize,
}

impl Positions {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            text.bytes()
                .enumerate()
                .filter_map(|(i, b)| (b == b'\n').then_some(i + 1)),
        );
        Self {
            starts,
            len: text.len(),
        }
    }

    pub fn at(&self, file: &str, start: usize, end: usize) -> SourceLocation {
        let start = start.min(self.len);
        let line = self.starts.partition_point(|&offset| offset <= start);
        SourceLocation {
            file: file.into(),
            line: Some(line),
            column: Some(start - self.starts[line - 1] + 1),
            byte_start: Some(start),
            byte_end: Some(end.min(self.len)),
        }
    }
}

pub(crate) fn location(file: &str, text: &str, start: usize, end: usize) -> SourceLocation {
    Positions::new(text).at(file, start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_page_endpoint_component_asset_and_config() {
        let classify =
            |path: &str| kind(Path::new(path), Path::new("src/pages"), Path::new("public"));
        assert_eq!(classify("src/pages/index.astro"), Some(SourceKind::Page));
        assert_eq!(
            classify("src/pages/api.json.ts"),
            Some(SourceKind::Endpoint)
        );
        assert_eq!(classify("src/lib/card.tsx"), Some(SourceKind::Component));
        assert_eq!(classify("public/sitemap.xml"), Some(SourceKind::Asset));
        assert_eq!(
            classify("astro.config.mjs"),
            Some(SourceKind::Configuration)
        );
    }

    #[test]
    fn rejects_parent_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::new(dir.path()).unwrap();
        assert!(matches!(
            workspace.project(".."),
            Err(ScanError::Unauthorized)
        ));
        assert!(matches!(
            read(&workspace, Path::new("../secret"), 1024),
            Err(ScanError::Unauthorized)
        ));
    }
}
