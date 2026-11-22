use super::{Extracted, ExtractedLink, Issue, IssueKind, Prerender, js};
use crate::{discovery::Positions, errors::ScanError, models::Extractor};
use oxc_span::SourceType;
use tree_sitter::{Node, Parser};

pub(crate) struct AstroParser(Parser);

fn child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    node.named_children(&mut node.walk())
        .find(|item| item.kind() == kind)
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    source.get(node.byte_range()).unwrap_or_default()
}

impl AstroParser {
    pub fn new() -> Result<Self, ScanError> {
        let mut parser = Parser::new();
        parser.set_language(&tree_sitter_astro_next::LANGUAGE.into())?;
        Ok(Self(parser))
    }

    pub fn parse(
        &mut self,
        file: &str,
        source: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Extracted, ScanError> {
        let mut progress = |_: &tree_sitter::ParseState| {
            if cancelled() {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        };
        let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
        let Some(tree) = self.0.parse_with_options(
            &mut |offset, _| source.as_bytes().get(offset..).unwrap_or_default(),
            None,
            Some(options),
        ) else {
            self.0.reset();
            if cancelled() {
                return Err(ScanError::Cancelled);
            }
            return Ok(Extracted {
                issues: vec![Issue::file(file, Extractor::Astro, IssueKind::AstroBudget)],
                ..Extracted::default()
            });
        };
        let mut out = Extracted::default();
        let positions = Positions::new(source);
        if tree.root_node().has_error() {
            let mut node = tree.root_node();
            while !node.is_error() && !node.is_missing() {
                let mut cursor = node.walk();
                let Some(error) = node
                    .children(&mut cursor)
                    .find(|child| child.has_error() || child.is_missing())
                else {
                    break;
                };
                node = error;
            }
            return Ok(Extracted {
                issues: vec![Issue {
                    location: positions.at(file, node.start_byte(), node.end_byte()),
                    extractor: Extractor::Astro,
                    kind: IssueKind::AstroSyntax,
                }],
                ..Extracted::default()
            });
        }
        let mut tags = Vec::new();
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            if cancelled() {
                return Err(ScanError::Cancelled);
            }
            if node.is_error() || node.is_missing() || node.kind() == "erroneous_end_tag" {
                return Ok(Extracted {
                    issues: vec![Issue {
                        location: positions.at(file, node.start_byte(), node.end_byte()),
                        extractor: Extractor::Astro,
                        kind: IssueKind::AstroSyntax,
                    }],
                    ..Extracted::default()
                });
            }
            match node.kind() {
                "frontmatter_js_block" => {
                    let frontmatter = js::parse(
                        file,
                        source,
                        node.start_byte(),
                        node.end_byte(),
                        SourceType::ts(),
                    );
                    if !frontmatter.issues.is_empty() {
                        return Ok(frontmatter);
                    }
                    out.merge(frontmatter);
                }
                "script_element" => {
                    if let Some(script) = child(node, "raw_text") {
                        let external_type = child(node, "start_tag").is_some_and(|tag| {
                            tag.named_children(&mut tag.walk()).any(|attr| {
                                child(attr, "attribute_name")
                                    .is_some_and(|name| text(name, source) == "type")
                                    && !text(attr, source).contains("module")
                                    && !text(attr, source).contains("javascript")
                            })
                        });
                        if !external_type {
                            let mut script = js::parse(
                                file,
                                source,
                                script.start_byte(),
                                script.end_byte(),
                                SourceType::ts(),
                            );
                            script.imports.clear();
                            script.static_paths = None;
                            script.prerender = Prerender::Inherit;
                            out.merge(script);
                        }
                    }
                }
                "start_tag" | "self_closing_tag" => {
                    let Some(name) = child(node, "tag_name") else {
                        continue;
                    };
                    let tag = text(name, source);
                    if tag.starts_with(char::is_uppercase) {
                        tags.push((tag, name.start_byte(), name.end_byte()));
                    }
                    for attr in node
                        .named_children(&mut node.walk())
                        .filter(|item| item.kind() == "attribute")
                    {
                        let name = child(attr, "attribute_name").map(|name| text(name, source));
                        if name == Some("set:html") {
                            out.issues.push(Issue {
                                location: positions.at(file, attr.start_byte(), attr.end_byte()),
                                extractor: Extractor::Astro,
                                kind: IssueKind::RawHtml,
                            });
                        }
                        let is_anchor = matches!(tag.to_ascii_lowercase().as_str(), "a" | "area");
                        if !name.is_some_and(|name| js::link_attribute(tag, name))
                            && !(name.is_none() && is_anchor)
                        {
                            continue;
                        }
                        let value = if let Some(quoted) = child(attr, "quoted_attribute_value") {
                            Some(js::decode_entities(
                                child(quoted, "attribute_value")
                                    .map_or("", |inner| text(inner, source)),
                            ))
                        } else if let Some(value) = child(attr, "attribute_value") {
                            Some(js::decode_entities(text(value, source)))
                        } else if let Some(expr) = child(attr, "attribute_interpolation")
                            .and_then(|interpolation| child(interpolation, "attribute_js_expr"))
                        {
                            js::string_expression(text(expr, source))
                        } else if let Some(template) = child(attr, "attribute_backtick_string") {
                            js::string_expression(text(template, source))
                        } else {
                            None
                        };
                        out.links.push(ExtractedLink {
                            start: attr.start_byte(),
                            end: attr.end_byte(),
                            value,
                            extractor: Extractor::Astro,
                            render_context: is_anchor && name.is_some(),
                        });
                    }
                }
                "html_interpolation" => {
                    let raw = text(node, source);
                    if raw.len() >= 2 {
                        let allocator = oxc_allocator::Allocator::default();
                        if oxc_parser::Parser::new(
                            &allocator,
                            &raw[1..raw.len() - 1],
                            SourceType::tsx(),
                        )
                        .parse_expression()
                        .is_err()
                        {
                            out.issues.push(Issue {
                                location: positions.at(file, node.start_byte(), node.end_byte()),
                                extractor: Extractor::Astro,
                                kind: IssueKind::TemplateExpression,
                            });
                        }
                    }
                }
                _ => {}
            }
            stack.extend(node.named_children(&mut node.walk()));
        }
        for (tag, start, end) in tags {
            // Only frontmatter imports are valid Astro component bindings.
            if let Some((_, path)) = out
                .imports
                .iter()
                .find(|(name, _)| name.as_deref() == Some(tag))
                && path.starts_with('.')
                && path.ends_with(".astro")
            {
                out.renders.push(path.clone());
            } else if !matches!(tag, "Fragment" | "Link" | "NavLink") {
                out.issues.push(Issue {
                    location: positions.at(file, start, end),
                    extractor: Extractor::Astro,
                    kind: IssueKind::ComponentOwnership,
                });
            }
        }
        Ok(out)
    }
}
