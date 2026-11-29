use super::{Extracted, ExtractedLink, Issue, IssueKind, Prerender, StaticPaths};
use crate::{discovery::location, models::Extractor};
use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};
use std::path::Path;

pub(crate) fn literal(expr: &Expression<'_>) -> Option<String> {
    match expr.without_parentheses() {
        Expression::StringLiteral(value) => value.value.as_str().map(str::to_owned),
        Expression::TemplateLiteral(value) if value.expressions.is_empty() => value
            .quasis
            .first()?
            .value
            .cooked
            .as_ref()?
            .as_str()
            .map(str::to_owned),
        _ => None,
    }
}

pub(super) fn string_expression(text: &str) -> Option<String> {
    let allocator = Allocator::default();
    let node = Parser::new(&allocator, text, SourceType::ts())
        .parse_expression()
        .ok()?;
    literal(&node)
}

pub(super) fn object_field<'a>(
    object: &'a ObjectExpression<'a>,
    field: &str,
) -> Option<&'a Expression<'a>> {
    let mut value = None;
    for item in &object.properties {
        let ObjectPropertyKind::ObjectProperty(prop) = item else {
            return None;
        };
        if prop.key.is_computed() {
            return None;
        }
        if prop
            .key
            .static_name()
            .is_some_and(|name| name.as_str() == Some(field))
        {
            if value.is_some() {
                return None;
            }
            value = Some(&prop.value);
        }
    }
    value
}

fn static_paths(expr: &Expression<'_>) -> Option<StaticPaths> {
    let Expression::ArrayExpression(array) = expr.without_parentheses() else {
        return None;
    };
    array
        .elements
        .iter()
        .map(|item| {
            let Expression::ObjectExpression(entry) = item.as_expression()? else {
                return None;
            };
            let Expression::ObjectExpression(params) = object_field(entry, "params")? else {
                return None;
            };
            params
                .properties
                .iter()
                .map(|item| {
                    let ObjectPropertyKind::ObjectProperty(property) = item else {
                        return None;
                    };
                    if property.key.is_computed() || property.method {
                        return None;
                    }
                    let name = property.key.static_name()?.as_str()?.to_owned();
                    let value = match property.value.without_parentheses() {
                        Expression::Identifier(_) => return None,
                        Expression::UnaryExpression(expr)
                            if expr.operator.as_str() == "void"
                                && matches!(expr.argument, Expression::NumericLiteral(_)) =>
                        {
                            None
                        }
                        Expression::NumericLiteral(value) if value.value.is_finite() => {
                            Some(value.value.to_string())
                        }
                        value => Some(literal(value)?),
                    };
                    Some((name, value))
                })
                .collect()
        })
        .collect()
}

fn return_array<'a>(body: &'a FunctionBody<'a>) -> Option<&'a Expression<'a>> {
    let [Statement::ReturnStatement(statement)] = body.statements.as_slice() else {
        return None;
    };
    statement.argument.as_ref()
}

fn declared_paths(declaration: &Declaration<'_>) -> Option<StaticPaths> {
    match declaration {
        Declaration::FunctionDeclaration(function)
            if function.id.as_ref()?.name == "getStaticPaths" && !function.generator =>
        {
            static_paths(return_array(function.body.as_ref()?)?)
        }
        Declaration::VariableDeclaration(declaration)
            if declaration.kind == VariableDeclarationKind::Const =>
        {
            let [value] = declaration.declarations.as_slice() else {
                return None;
            };
            if value.id.get_identifier_name()? != "getStaticPaths" {
                return None;
            }
            let Expression::ArrowFunctionExpression(function) = value.init.as_ref()? else {
                return None;
            };
            match &function.body {
                ArrowFunctionBody::FunctionBody(body) => static_paths(return_array(body)?),
                body => static_paths(body.as_expression()?),
            }
        }
        _ => None,
    }
}

pub(super) fn link_attribute(tag: &str, name: &str) -> bool {
    (tag.eq_ignore_ascii_case("a") || tag.eq_ignore_ascii_case("area"))
        && name.eq_ignore_ascii_case("href")
        || matches!(tag, "Link" | "NavLink") && matches!(name, "href" | "to")
}

pub(super) fn decode_entities(value: &str) -> String {
    if !value.contains('&') {
        return value.into();
    }
    let escaped = value
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let doc = scraper::Html::parse_fragment(&format!("<a href=\"{escaped}\"></a>"));
    doc.tree
        .nodes()
        .filter_map(|node| node.value().as_element())
        .find_map(|element| element.attr("href"))
        .unwrap_or(value)
        .into()
}

struct Visitor {
    out: Extracted,
    offset: usize,
    render_context: bool,
}

impl Visitor {
    fn push(&mut self, span: Span, value: Option<String>, render_context: bool) {
        self.out.links.push(ExtractedLink {
            start: self.offset + span.start as usize,
            end: self.offset + span.end as usize,
            value,
            extractor: Extractor::Oxc,
            render_context,
        });
    }
}

impl<'a> Visit<'a> for Visitor {
    fn visit_import_declaration(&mut self, declaration: &ImportDeclaration<'a>) {
        if declaration.import_kind.is_type() {
            return;
        }
        let default = declaration.specifiers.as_ref().and_then(|specifiers| {
            specifiers.iter().find_map(|item| match item {
                ImportDeclarationSpecifier::ImportDefaultSpecifier(item) => {
                    Some(item.local.name.to_string())
                }
                _ => None,
            })
        });
        if let Some(source) = declaration.source.value.as_str() {
            self.out.imports.push((default, source.into()));
        }
    }

    fn visit_jsx_opening_element(&mut self, element: &JSXOpeningElement<'a>) {
        let tag = match &element.name {
            JSXElementName::Identifier(name) => name.name.as_str(),
            JSXElementName::IdentifierReference(name) => name.name.as_str(),
            _ => "",
        };
        for attribute in &element.attributes {
            match attribute {
                JSXAttributeItem::Attribute(attr) => {
                    if !matches!(&attr.name, JSXAttributeName::Identifier(name) if link_attribute(tag, name.name.as_str()))
                    {
                        continue;
                    }
                    let value = match &attr.value {
                        Some(JSXAttributeValue::StringLiteral(value)) => {
                            value.value.as_str().map(decode_entities)
                        }
                        Some(JSXAttributeValue::ExpressionContainer(container)) => {
                            container.expression.as_expression().and_then(literal)
                        }
                        _ => None,
                    };
                    self.push(
                        attr.span,
                        value,
                        self.render_context && matches!(tag, "a" | "area"),
                    );
                }
                JSXAttributeItem::SpreadAttribute(attr)
                    if matches!(tag, "a" | "area" | "Link" | "NavLink") =>
                {
                    self.push(attr.span, None, false);
                }
                _ => {}
            }
        }
        walk::walk_jsx_opening_element(self, element);
    }

    fn visit_variable_declarator(&mut self, declaration: &VariableDeclarator<'a>) {
        if declaration.id.get_identifier_name().is_some_and(|name| {
            matches!(
                name.as_str(),
                "nav" | "navigation" | "navLinks" | "menuItems" | "navigationLinks" | "footerLinks"
            )
        }) && let Some(Expression::ArrayExpression(array)) = &declaration.init
        {
            for item in &array.elements {
                if let Some(Expression::ObjectExpression(object)) = item.as_expression()
                    && let Some(value) =
                        object_field(object, "href").or_else(|| object_field(object, "to"))
                {
                    self.push(value.span(), literal(value), false);
                }
            }
        }
        walk::walk_variable_declarator(self, declaration);
    }
}

pub(super) fn parse(
    file: &str,
    text: &str,
    start: usize,
    end: usize,
    source_type: SourceType,
) -> Extracted {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &text[start..end], source_type).parse();
    if !parsed.diagnostics.is_empty() {
        return Extracted {
            issues: vec![Issue {
                location: location(file, text, start, end),
                extractor: Extractor::Oxc,
                kind: IssueKind::JavaScriptSyntax,
            }],
            ..Extracted::default()
        };
    }
    let mut visitor = Visitor {
        out: Extracted::default(),
        offset: start,
        render_context: false,
    };
    visitor.visit_program(&parsed.program);
    for item in &parsed.program.body {
        if let Statement::ExportDeclaration(decl) = item {
            if let Some(paths) = declared_paths(&decl.declaration) {
                visitor.out.static_paths = Some(paths);
            }
            if let Declaration::VariableDeclaration(vars) = &decl.declaration {
                for declaration in &vars.declarations {
                    if declaration
                        .id
                        .get_identifier_name()
                        .is_some_and(|name| name == "prerender")
                    {
                        visitor.out.prerender = match &declaration.init {
                            Some(Expression::BooleanLiteral(value)) => {
                                Prerender::Explicit(value.value)
                            }
                            _ => Prerender::Unknown,
                        };
                    }
                }
            }
        } else if matches!(
            item,
            Statement::ExportNamedDeclaration(_)
                | Statement::ExportFromDeclaration(_)
                | Statement::ExportAllDeclaration(_)
        ) {
            // A re-export can alter a route's prerender status. Do not claim exhaustiveness.
            visitor.out.prerender = Prerender::Unknown;
        }
    }
    visitor.out
}

pub(crate) fn source(file: &str, text: &str) -> Extracted {
    let ty = SourceType::from_path(Path::new(file)).unwrap_or_else(|_| SourceType::ts());
    parse(file, text, 0, text.len(), ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_jsx_and_named_navigation_but_ignores_unrelated_strings() {
        let out = source(
            "file.tsx",
            r#"
            import Card from './Card.astro';
            const message = "/unrelated";
            const nav = [
                { href: "/menu" },
                { "to": "/quoted" },
                { ["href"]: "/computed" },
                { href: "/ambiguous", [key]: "/override" }
            ];
            const jsx = <><a href="/one&amp;x"/><NavLink to={`/blog/${slug}`}/></>;
        "#,
        );
        assert!(out.issues.is_empty());
        assert_eq!(
            out.imports,
            vec![(Some("Card".into()), "./Card.astro".into())]
        );
        assert_eq!(
            out.links
                .into_iter()
                .map(|link| link.value)
                .collect::<Vec<_>>(),
            vec![
                Some("/menu".into()),
                Some("/quoted".into()),
                Some("/one&x".into()),
                None
            ]
        );
    }
}
