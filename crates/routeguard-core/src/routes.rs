use crate::parsers::IssueKind;
use crate::{
    layout::Layout,
    models::{
        Extractor, Framework, Resolution, Route, RouteKind, RoutePattern, RouteSegment, SourceFile,
        SourceKind, SourceLocation,
    },
    parsers::Issue,
    resolution::{deploy_path, display_path, encode_segment},
};
use std::path::Path;

pub(crate) fn extract(file: &SourceFile, layout: &Layout) -> Result<Option<Route>, Issue> {
    if !matches!(file.kind, SourceKind::Page | SourceKind::Endpoint) {
        return Ok(None);
    }
    let path = Path::new(&file.path);
    let relative = path
        .strip_prefix(&layout.pages)
        .map_err(|_| Issue::file(&file.path, Extractor::Filesystem, IssueKind::RouteLayout))?;
    let endpoint = file.kind == SourceKind::Endpoint;
    let mut parts: Vec<&str> = relative.iter().filter_map(|part| part.to_str()).collect();
    let Some(file_name) = parts.pop() else {
        return Ok(None);
    };
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    if stem != "index" {
        parts.push(stem);
    }
    if stem.starts_with('_') || parts.iter().any(|part| part.starts_with(['_', '.'])) {
        return Ok(None);
    }
    let invalid = || Issue::file(&file.path, Extractor::Filesystem, IssueKind::RoutePattern);
    let mut segments = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (index, part) in parts.iter().enumerate() {
        let segment = parse_segment(part, index + 1 == parts.len()).ok_or_else(invalid)?;
        if let RouteSegment::Parameter { name, .. } | RouteSegment::Rest { name } = &segment
            && !names.insert(name.clone())
        {
            return Err(invalid());
        }
        segments.push(segment);
    }
    let dynamic = !names.is_empty();
    if layout.base != "/" {
        let base =
            layout
                .base
                .trim_start_matches('/')
                .split('/')
                .map(|value| RouteSegment::Literal {
                    value: value.into(),
                });
        segments.splice(0..0, base);
    }
    let path = if segments.is_empty() {
        "/".into()
    } else {
        format!(
            "/{}",
            segments
                .iter()
                .map(|segment| match segment {
                    RouteSegment::Literal { value } => value.clone(),
                    RouteSegment::Parameter {
                        name,
                        prefix,
                        suffix,
                    } => format!("{prefix}[{name}]{suffix}"),
                    RouteSegment::Rest { name } => format!("[...{name}]"),
                })
                .collect::<Vec<_>>()
                .join("/")
        )
    };
    let kind = match (dynamic, endpoint) {
        (false, false) => RouteKind::Static,
        (false, true) => RouteKind::Endpoint,
        (true, false) => RouteKind::Dynamic,
        (true, true) => RouteKind::DynamicEndpoint,
    };
    Ok(Some(Route {
        id: file.path.clone(),
        path: display_path(&path, layout.slash, endpoint),
        framework: Framework::Astro,
        kind,
        resolution: if dynamic {
            Resolution::Unresolved
        } else {
            Resolution::Matched
        },
        pattern: dynamic.then_some(RoutePattern {
            segments,
            known_paths: vec![],
            exhaustive: false,
        }),
        source: SourceLocation::file(&file.path),
    }))
}

fn parse_segment(part: &str, terminal: bool) -> Option<RouteSegment> {
    let Some((prefix, suffix)) = part.split_once('[') else {
        return (!part.contains(']') && !part.is_empty()).then(|| RouteSegment::Literal {
            value: encode_segment(part),
        });
    };
    let (name, suffix) = suffix.split_once(']')?;
    if prefix.contains(']') || suffix.contains(['[', ']']) {
        return None;
    }
    let rest = name.starts_with("...");
    let name = name.strip_prefix("...").unwrap_or(name);
    if name.is_empty() || !name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric()) {
        return None;
    }
    if rest {
        if !terminal || !prefix.is_empty() || !suffix.is_empty() {
            return None;
        }
        Some(RouteSegment::Rest { name: name.into() })
    } else {
        Some(RouteSegment::Parameter {
            name: name.into(),
            prefix: encode_segment(prefix),
            suffix: encode_segment(suffix),
        })
    }
}

pub(crate) fn matches(pattern: &RoutePattern, key: &str) -> bool {
    let mut parts = key
        .trim_start_matches('/')
        .split('/')
        .filter(|part| !part.is_empty());
    for segment in &pattern.segments {
        let matched = match segment {
            RouteSegment::Literal { value } => parts.next() == Some(value),
            RouteSegment::Parameter { prefix, suffix, .. } => parts
                .next()
                .and_then(|part| part.strip_prefix(prefix))
                .and_then(|part| part.strip_suffix(suffix))
                .is_some_and(|value| !value.is_empty()),
            RouteSegment::Rest { .. } => return true,
        };
        if !matched {
            return false;
        }
    }
    parts.next().is_none()
}

pub(crate) fn known_paths(
    pattern: &mut RoutePattern,
    entries: Vec<Vec<(String, Option<String>)>>,
) -> bool {
    let mut keys = Vec::new();
    for params in entries {
        let mut names = std::collections::BTreeMap::new();
        for (name, value) in &params {
            if names.insert(name.as_str(), value.as_deref()).is_some() {
                return false;
            }
        }
        let mut parts = Vec::new();
        for segment in &pattern.segments {
            match segment {
                RouteSegment::Literal { value } => parts.push(value.clone()),
                RouteSegment::Parameter {
                    name,
                    prefix,
                    suffix,
                } => {
                    let Some(Some(value)) = names.remove(name.as_str()) else {
                        return false;
                    };
                    if value.contains('/') || matches!(value, "" | "." | "..") {
                        return false;
                    }
                    parts.push(format!("{prefix}{}{suffix}", encode_segment(value)));
                }
                RouteSegment::Rest { name } => {
                    let Some(value) = names.remove(name.as_str()) else {
                        return false;
                    };
                    if let Some(value) = value {
                        for part in value.split('/') {
                            if matches!(part, "" | "." | "..") {
                                return false;
                            }
                            parts.push(encode_segment(part));
                        }
                    }
                }
            }
        }
        if !names.is_empty() {
            return false;
        }
        keys.push(format!("/{}", parts.join("/")));
    }
    keys.sort();
    keys.dedup();
    pattern.known_paths = keys;
    pattern.exhaustive = true;
    true
}

pub(crate) fn public_url(file: &str, layout: &Layout) -> Option<String> {
    let path = Path::new(file).strip_prefix(&layout.public).ok()?;
    let encoded = path
        .iter()
        .map(|part| encode_segment(&part.to_string_lossy()))
        .collect::<Vec<_>>()
        .join("/");
    Some(deploy_path(&layout.base, &format!("/{encoded}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_index_endpoints_and_patterns() {
        let extract_path = |name: &str, kind| {
            extract(
                &SourceFile {
                    path: name.into(),
                    kind,
                    size_bytes: 0,
                },
                &Layout::default(),
            )
            .unwrap()
            .unwrap()
        };
        assert_eq!(
            extract_path("src/pages/index.astro", SourceKind::Page).path,
            "/"
        );
        assert_eq!(
            extract_path("src/pages/blog/index.astro", SourceKind::Page).path,
            "/blog"
        );
        assert_eq!(
            extract_path("src/pages/feed.xml.ts", SourceKind::Endpoint).path,
            "/feed.xml"
        );
        let mut pattern = extract_path("src/pages/blog/[slug].astro", SourceKind::Page)
            .pattern
            .unwrap();
        assert!(matches(&pattern, "/blog/a"));
        assert!(!matches(&pattern, "/blog/a/b"));
        assert!(!matches(&pattern, "/blog/"));
        assert!(known_paths(
            &mut pattern,
            vec![vec![("slug".into(), Some("café".into()))]]
        ));
        assert_eq!(pattern.known_paths, vec!["/blog/caf%C3%A9"]);
        let rest = extract_path("src/pages/[...all].astro", SourceKind::Page)
            .pattern
            .unwrap();
        assert!(matches(&rest, "/"));
        assert!(matches(&rest, "/a/b"));
    }
}
