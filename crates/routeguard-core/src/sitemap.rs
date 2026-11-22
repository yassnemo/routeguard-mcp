use crate::parsers::IssueKind;
use crate::{
    discovery::{Positions, read},
    errors::ScanError,
    layout::Layout,
    models::{Extractor, LinkKind, SitemapStatus, SitemapSummary, SourceLocation},
    parsers::Issue,
    resolution::{base_path, destination},
};
use quick_xml::{Reader, events::Event};
use std::{collections::BTreeMap, path::Path};
use url::Url;

pub(crate) struct Sitemap {
    pub summary: SitemapSummary,
    pub entries: BTreeMap<String, SourceLocation>,
    pub issue: Option<Issue>,
}

fn entries(
    file: &str,
    text: &str,
    layout: &Layout,
    cancelled: &dyn Fn() -> bool,
) -> Result<BTreeMap<String, SourceLocation>, Issue> {
    let mut reader = Reader::from_str(text.strip_prefix('\u{feff}').unwrap_or(text));
    reader.config_mut().check_end_names = true;
    let positions = Positions::new(text);
    let mut stack = Vec::new();
    let mut urls = BTreeMap::new();
    let mut raw = String::new();
    let mut seen_loc = false;
    let mut root_closed = false;
    let mut loc_start = 0;
    let mut count = 0;
    let mut file_origin = layout.site.clone();
    loop {
        let offset = reader.buffer_position() as usize;
        let issue = |kind| Issue {
            location: positions.at(file, offset, offset),
            extractor: Extractor::Xml,
            kind,
        };
        if cancelled() {
            return Err(issue(IssueKind::SitemapCancelled));
        }
        let event = reader
            .read_event()
            .map_err(|_| issue(IssueKind::XmlSyntax))?;
        match event {
            Event::Start(tag) => {
                let name = tag.local_name();
                let name = name.as_ref();
                if stack.is_empty() && (root_closed || name != "urlset") {
                    return Err(issue(IssueKind::XmlRoot));
                }
                if stack.as_slice() == ["urlset"] && name == "url" {
                    seen_loc = false;
                }
                if stack.as_slice() == ["urlset", "url"] && name == "loc" {
                    if seen_loc {
                        return Err(issue(IssueKind::MultipleLoc));
                    }
                    seen_loc = true;
                    loc_start = offset;
                    raw.clear();
                } else if stack.as_slice() == ["urlset", "url", "loc"] {
                    return Err(issue(IssueKind::NestedLoc));
                }
                if stack.len() >= 32 {
                    return Err(issue(IssueKind::XmlDepth));
                }
                stack.push(name.to_owned());
            }
            Event::End(_) => {
                if stack.as_slice() == ["urlset", "url", "loc"] {
                    count += 1;
                    if count > 50_000 {
                        return Err(issue(IssueKind::XmlBudget));
                    }
                    let raw = raw.trim();
                    if raw.is_empty() {
                        return Err(issue(IssueKind::EmptyLoc));
                    }
                    if raw.starts_with('/') && !raw.starts_with("//") {
                        let _ = base_path(raw)
                            .or_else(|| destination(Some(raw), None, None).key)
                            .ok_or_else(|| issue(IssueKind::InvalidLoc))?;
                    } else {
                        let url = Url::parse(raw).map_err(|_| issue(IssueKind::InvalidLoc))?;
                        if !matches!(url.scheme(), "http" | "https")
                            || url.host().is_none()
                            || !url.username().is_empty()
                            || url.password().is_some()
                        {
                            return Err(issue(IssueKind::LocScheme));
                        }
                        if file_origin.is_none() {
                            file_origin = Some(url);
                        }
                    }
                    let dest = destination(Some(raw), None, file_origin.as_ref());
                    if dest.kind == LinkKind::External {
                        return Err(issue(IssueKind::LocOrigin));
                    }
                    let path = dest.key.ok_or_else(|| issue(IssueKind::LocPath))?;
                    urls.entry(path)
                        .or_insert_with(|| positions.at(file, loc_start, loc_start));
                }
                if stack.as_slice() == ["urlset", "url"] && !seen_loc {
                    return Err(issue(IssueKind::MissingLoc));
                }
                stack.pop().ok_or_else(|| issue(IssueKind::XmlSyntax))?;
                if stack.is_empty() {
                    root_closed = true;
                }
            }
            Event::Text(value) => {
                let value = value.xml10_content();
                if stack.as_slice() == ["urlset", "url", "loc"] {
                    raw.push_str(&value);
                } else if stack.is_empty() && !value.trim().is_empty() {
                    return Err(issue(IssueKind::XmlOutsideRoot));
                }
            }
            Event::CData(value) if stack.as_slice() == ["urlset", "url", "loc"] => {
                raw.push_str(&value);
            }
            Event::GeneralRef(value) if stack.as_slice() == ["urlset", "url", "loc"] => {
                if let Some(character) = value
                    .resolve_char_ref()
                    .map_err(|_| issue(IssueKind::XmlEntity))?
                {
                    raw.push(character);
                } else {
                    let name = &*value;
                    raw.push_str(
                        quick_xml::escape::resolve_predefined_entity(name)
                            .ok_or_else(|| issue(IssueKind::XmlUnsupportedEntity))?,
                    );
                }
            }
            Event::Empty(tag) => {
                let name = tag.local_name();
                if stack.is_empty() {
                    if root_closed || name.as_ref() != "urlset" {
                        return Err(issue(IssueKind::XmlRoot));
                    }
                    root_closed = true;
                } else if (stack.as_slice() == ["urlset"] && name.as_ref() == "url")
                    || (stack.as_slice() == ["urlset", "url"] && name.as_ref() == "loc")
                {
                    return Err(issue(IssueKind::MissingLoc));
                }
            }
            Event::DocType(_) => {
                return Err(issue(IssueKind::XmlDocType));
            }
            Event::Eof => {
                if !root_closed || !stack.is_empty() {
                    return Err(issue(IssueKind::XmlIncomplete));
                }
                return Ok(urls);
            }
            _ => {}
        }
    }
}

pub(crate) fn load(
    root: &crate::Workspace,
    path: &Path,
    enabled: bool,
    limit: u64,
    layout: &Layout,
    cancelled: &dyn Fn() -> bool,
) -> Result<Sitemap, ScanError> {
    if !crate::config::local_relative(path) {
        return Err(ScanError::Unauthorized);
    }
    let path_name = crate::discovery::portable(path);
    let mut sitemap = Sitemap {
        summary: SitemapSummary {
            status: SitemapStatus::NotConfigured,
            path: None,
            entries: 0,
            missing: 0,
            stale: 0,
            unresolved: 0,
        },
        entries: BTreeMap::new(),
        issue: None,
    };
    if !enabled {
        sitemap.summary.status = SitemapStatus::Disabled;
    } else if !path.as_os_str().is_empty() {
        sitemap.summary.path = Some(path_name.clone());
        match read(root, path, limit) {
            Err(ScanError::Unauthorized) => return Err(ScanError::Unauthorized),
            Err(_) | Ok(None) => {
                sitemap.issue = Some(Issue::file(
                    &path_name,
                    Extractor::Xml,
                    IssueKind::SitemapRead,
                ))
            }
            Ok(Some(text)) => match entries(&path_name, &text, layout, cancelled) {
                Ok(entries) => sitemap.entries = entries,
                Err(issue) => sitemap.issue = Some(issue),
            },
        }
        if cancelled() {
            return Err(ScanError::Cancelled);
        }
        sitemap.summary.entries = sitemap.entries.len();
        sitemap.summary.status = if sitemap.issue.is_some() {
            SitemapStatus::Unavailable
        } else {
            SitemapStatus::Compared
        };
    }
    Ok(sitemap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_loc_with_entities_and_rejects_malformed_input() {
        let parse = |text| entries("sitemap.xml", text, &Layout::default(), &|| false);
        let valid =
            parse("<urlset><url><loc>https://example.test/hello?q=1&amp;x=2</loc></url></urlset>")
                .unwrap();
        assert!(valid.contains_key("/hello"));
        assert!(parse("<urlset><url><loc>/hello</url></urlset>").is_err());
        assert!(parse("<urlset><url/></urlset>").is_err());
        assert!(parse("<!DOCTYPE urlset><urlset/>").is_err());
    }
}
