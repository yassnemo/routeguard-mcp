use crate::{
    models::{LinkKind, Resolution, Route, TrailingSlash},
    routes::matches,
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
const MAX_URL_BYTES: usize = 2_048;

pub(crate) fn encode_segment(value: &str) -> String {
    utf8_percent_encode(value, SEGMENT).to_string()
}

fn valid_encoding(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.iter().enumerate().all(|(i, byte)| {
        *byte != b'%'
            || bytes
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

pub(crate) fn path_key(path: &str) -> Option<String> {
    if !path.starts_with('/') || !valid_encoding(path) {
        return None;
    }
    let path = path
        .strip_suffix('/')
        .filter(|s| !s.is_empty())
        .unwrap_or(path);
    let segments = path
        .split('/')
        .map(|segment| {
            let decoded = percent_decode_str(segment).decode_utf8().ok()?;
            if decoded.chars().any(char::is_control) {
                return None;
            }
            Some(encode_segment(&decoded))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(segments.join("/"))
}

pub(crate) fn base_path(value: &str) -> Option<String> {
    if value.len() > MAX_URL_BYTES
        || !value.starts_with('/')
        || value.contains("//")
        || value.contains(['\\', '?', '#'])
        || value.split('/').any(|segment| {
            let decoded = percent_decode_str(segment).decode_utf8_lossy();
            matches!(decoded.as_ref(), "." | "..") || decoded.contains(['/', '\\'])
        })
    {
        return None;
    }
    path_key(value)
}

pub(crate) fn display_path(key: &str, slash: TrailingSlash, endpoint: bool) -> String {
    if !endpoint && key != "/" && slash == TrailingSlash::Always {
        return format!("{key}/");
    }
    key.into()
}

pub(crate) fn deploy_path(base: &str, route: &str) -> String {
    if base == "/" {
        route.into()
    } else if route == "/" {
        base.into()
    } else {
        format!("{base}{route}")
    }
}

pub(crate) struct Destination {
    pub kind: LinkKind,
    pub key: Option<String>,
    pub raw: Option<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

impl Destination {
    fn new(kind: LinkKind) -> Self {
        Self {
            kind,
            key: None,
            raw: None,
            query: None,
            fragment: None,
        }
    }
}

fn same_origin(url: &Url, site: &Url) -> bool {
    url.origin() == site.origin()
}

pub(crate) fn destination(
    value: Option<&str>,
    owner: Option<&str>,
    site: Option<&Url>,
) -> Destination {
    let Some(value) = value else {
        return Destination::new(LinkKind::Dynamic);
    };
    let raw = value.trim_matches(' ');
    if raw.len() > MAX_URL_BYTES || raw.contains('\\') || raw.chars().any(char::is_control) {
        return Destination::new(LinkKind::Invalid);
    }
    let kind = if raw.starts_with('#') {
        LinkKind::Fragment
    } else if raw.starts_with('/') {
        LinkKind::Internal
    } else {
        LinkKind::Relative
    };
    let absolute = raw
        .split(['/', '?', '#'])
        .next()
        .is_some_and(|part| part.contains(':'))
        || raw.starts_with("//");
    let scheme = site.map_or("https", Url::scheme);
    let fallback = format!("{scheme}://routeguard.invalid");
    let origin = site.map_or(fallback, |site| site.origin().ascii_serialization());
    let Ok(context) = Url::parse(&format!("{origin}{}", owner.unwrap_or("/"))) else {
        return Destination::new(LinkKind::Invalid);
    };
    if absolute {
        let Ok(url) = context.join(raw) else {
            return Destination::new(LinkKind::Invalid);
        };
        if !matches!(url.scheme(), "http" | "https")
            || !site.is_some_and(|site| same_origin(&url, site))
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Destination::new(LinkKind::External);
        }
    }
    let mut out = Destination::new(if absolute { LinkKind::Internal } else { kind });
    // Keep URL structure for analysis while omitting query values and credentialed/non-web links.
    let (before_fragment, fragment) = raw
        .split_once('#')
        .map_or((raw, None), |(path, fragment)| (path, Some(fragment)));
    let (path, query) = before_fragment
        .split_once('?')
        .map_or((before_fragment, None), |(path, query)| (path, Some(query)));
    let raw_path = if absolute { None } else { Some(path) };
    if raw_path.is_some_and(|p| !valid_encoding(p)) {
        return Destination::new(LinkKind::Invalid);
    }
    out.query = query.map(|query| {
        query
            .split('&')
            .map(|pair| {
                pair.split_once('=')
                    .map_or("[redacted]".into(), |(name, _)| {
                        format!("{name}=[redacted]")
                    })
            })
            .collect::<Vec<_>>()
            .join("&")
    });
    out.fragment = fragment.map(str::to_owned);
    out.raw = Some(format!(
        "{}{}{}",
        raw_path.unwrap_or(""),
        out.query
            .as_ref()
            .map_or(String::new(), |q| format!("?{q}")),
        fragment.map_or(String::new(), |f| format!("#{f}"))
    ));
    if kind == LinkKind::Fragment && !absolute {
        return out;
    }
    if kind == LinkKind::Relative && owner.is_none() && !absolute {
        return out;
    }
    let Ok(url) = context.join(raw) else {
        return Destination::new(LinkKind::Invalid);
    };
    out.key = path_key(url.path());
    if absolute {
        out.raw = Some(format!(
            "{}{}{}",
            url.path(),
            out.query
                .as_ref()
                .map_or(String::new(), |q| format!("?{q}")),
            fragment.map_or(String::new(), |f| format!("#{f}"))
        ));
    }
    if out.key.is_none() {
        out.kind = LinkKind::Invalid;
    }
    out
}

#[derive(Default)]
struct Candidates<'a> {
    precedence: (bool, usize, bool, bool),
    routes: Vec<&'a str>,
}

impl<'a> Candidates<'a> {
    fn add(&mut self, route: &'a Route) {
        use crate::models::{RouteKind, RouteSegment};
        let pattern = route.pattern.as_ref();
        let rank = (
            pattern.is_none(),
            pattern.map_or(0, |pattern| pattern.segments.len()),
            pattern.is_some_and(|pattern| {
                !pattern
                    .segments
                    .iter()
                    .any(|segment| matches!(segment, RouteSegment::Rest { .. }))
            }),
            matches!(route.kind, RouteKind::Endpoint | RouteKind::DynamicEndpoint),
        );
        if rank > self.precedence {
            self.precedence = rank;
            self.routes.clear();
        }
        if rank == self.precedence {
            self.routes.push(&route.id);
        }
    }
}

pub(crate) struct Resolver<'a> {
    exact: BTreeMap<String, Candidates<'a>>,
    patterns: BTreeMap<String, Vec<&'a Route>>,
    assets: BTreeSet<String>,
    pub complete: bool,
}

impl<'a> Resolver<'a> {
    pub fn new(routes: &'a [Route], assets: BTreeSet<String>, complete: bool) -> Self {
        let mut resolver = Self {
            exact: BTreeMap::new(),
            patterns: BTreeMap::new(),
            assets,
            complete,
        };
        for route in routes {
            if let Some(pattern) = &route.pattern {
                for key in &pattern.known_paths {
                    resolver.exact.entry(key.clone()).or_default().add(route);
                }
                if !pattern.exhaustive {
                    let first = match pattern.segments.first() {
                        Some(crate::models::RouteSegment::Literal { value }) => value.as_str(),
                        _ => "",
                    };
                    resolver
                        .patterns
                        .entry(first.into())
                        .or_default()
                        .push(route);
                }
            } else if let Some(key) = path_key(&route.path) {
                resolver.exact.entry(key).or_default().add(route);
            }
        }
        resolver
    }

    pub fn lookup(&self, key: &str) -> (Resolution, Option<&'a str>, bool) {
        if let Some(candidates) = self.exact.get(key) {
            let [route] = candidates.routes.as_slice() else {
                return (Resolution::Unresolved, None, false);
            };
            return (Resolution::Matched, Some(route), false);
        }
        if self.assets.contains(key) {
            return (Resolution::Ignored, None, true);
        }
        let first = key
            .strip_prefix('/')
            .unwrap_or(key)
            .split('/')
            .next()
            .unwrap_or("");
        let mut candidates = self.patterns.get("").into_iter().flatten().chain(
            (!first.is_empty())
                .then(|| self.patterns.get(first))
                .flatten()
                .into_iter()
                .flatten(),
        );
        // A large wildcard bucket must not turn link resolution into quadratic work.
        if candidates.by_ref().take(128).any(|route| {
            route
                .pattern
                .as_ref()
                .is_some_and(|pattern| matches(pattern, key))
        }) || candidates.next().is_some()
            || !self.complete
        {
            return (Resolution::Unresolved, None, false);
        }
        (Resolution::Missing, None, false)
    }

    pub fn duplicate_static(&self) -> impl Iterator<Item = (&str, &[&'a str])> {
        self.exact.iter().filter_map(|(key, candidates)| {
            (candidates.routes.len() > 1).then_some((key.as_str(), candidates.routes.as_slice()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_urls_and_preserves_safe_suffixes() {
        let check = |raw: &str, owner: Option<&str>| destination(Some(raw), owner, None);
        assert_eq!(check("/", None).key.as_deref(), Some("/"));
        assert_eq!(
            check("../caf%C3%A9?q=1#team", Some("/docs/a/"))
                .key
                .as_deref(),
            Some("/docs/caf%C3%A9")
        );
        assert_eq!(check("/café/", None).key, check("/caf%C3%A9", None).key);
        assert_eq!(check("/%2f", None).key.as_deref(), Some("/%2F"));
        assert_eq!(
            check("/x?q=secret#team", None).query.as_deref(),
            Some("q=[redacted]")
        );
        assert_eq!(check("/x#team", None).fragment.as_deref(), Some("team"));
        assert_eq!(
            check("", Some("/nested/x")).key.as_deref(),
            Some("/nested/x")
        );
        assert_eq!(check("", None).key, None);
        assert_eq!(check("#top", None).kind, LinkKind::Fragment);
        assert_eq!(check("/%QQ", None).kind, LinkKind::Invalid);
        assert_eq!(
            check("mailto:test@example.com", None).kind,
            LinkKind::External
        );
        assert_eq!(check("//example.com/path", None).kind, LinkKind::External);
        assert_eq!(deploy_path("/base", "/about"), "/base/about");
        assert_eq!(base_path("/a/%2e/b"), None);
    }
}
