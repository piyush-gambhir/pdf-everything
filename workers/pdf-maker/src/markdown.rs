//! Markdown to HTML in the templates of pdf-worker.

use std::rc::Rc;

use html5ever::serialize::{SerializeOpts, serialize};
use html5ever::tendril::TendrilSink;
use html5ever::{Attribute, LocalName, QualName, local_name, ns, parse_document};
use markup5ever_rcdom::{Handle, Node, NodeData, RcDom, SerializableHandle};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Template {
    #[default]
    Github,
    Academic,
    Rca,
}

impl Template {
    pub const NAMES: [&str; 3] = ["github", "academic", "rca"];

    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "github" => Self::Github,
            "academic" => Self::Academic,
            "rca" => Self::Rca,
            _ => return None,
        })
    }

    fn page(self) -> &'static str {
        match self {
            Self::Github => include_str!("templates/github.html"),
            Self::Academic => include_str!("templates/academic.html"),
            Self::Rca => include_str!("templates/rca.html"),
        }
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// GitHub's Markdown with raw HTML let through, as `marked` converts it by default.
fn body(markdown: &str) -> String {
    let mut options = comrak::Options::default();
    options.extension.table = true;
    options.extension.strikethrough = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.render.r#unsafe = true;
    comrak::markdown_to_html(markdown, &options)
}

/// The whole page of a Markdown document.
pub fn page(markdown: &str, template: Template, title: Option<&str>) -> String {
    let (head, rest) = template
        .page()
        .split_once("{{title}}")
        .expect("a template has a title");
    let (style, foot) = rest.split_once("{{body}}").expect("a template has a body");
    let html = [
        head,
        &escape(title.unwrap_or("Document")),
        style,
        &body(markdown),
        foot,
    ]
    .concat();
    match template {
        Template::Rca => mark_report(&html),
        _ => html,
    }
}

fn name(node: &Node) -> Option<&LocalName> {
    match &node.data {
        NodeData::Element { name, .. } => Some(&name.local),
        _ => None,
    }
}

fn is(node: &Node, names: &[&str]) -> bool {
    name(node).is_some_and(|name| names.contains(&&**name))
}

/// The elements below a node, in document order.
fn below(node: &Handle) -> Vec<Handle> {
    let mut found = Vec::new();
    let mut waiting: Vec<Handle> = node.children.borrow().iter().rev().cloned().collect();
    while let Some(next) = waiting.pop() {
        waiting.extend(next.children.borrow().iter().rev().cloned());
        if name(&next).is_some() {
            found.push(next);
        }
    }
    found
}

fn text(node: &Handle) -> String {
    let mut text = String::new();
    let mut waiting = vec![Rc::clone(node)];
    while let Some(next) = waiting.pop() {
        if let NodeData::Text { contents } = &next.data {
            text.push_str(&contents.borrow());
        }
        waiting.extend(next.children.borrow().iter().rev().cloned());
    }
    text
}

fn add_class(node: &Node, class: &str) {
    let NodeData::Element { attrs, .. } = &node.data else {
        return;
    };
    let mut attributes = attrs.borrow_mut();
    if let Some(found) = attributes
        .iter_mut()
        .find(|attribute| attribute.name.local == local_name!("class"))
    {
        found.value = format!("{} {class}", found.value).into();
    } else {
        attributes.push(Attribute {
            name: QualName::new(None, ns!(), local_name!("class")),
            value: class.into(),
        });
    }
}

/// The cells of the rows that come first in their part of a table.
fn first_row_cells(table: &Handle) -> usize {
    let mut cells = Vec::new();
    for parent in std::iter::once(Rc::clone(table)).chain(below(table)) {
        let first = parent
            .children
            .borrow()
            .iter()
            .find(|child| name(child).is_some())
            .cloned();
        let Some(row) = first.filter(|row| is(row, &["tr"])) else {
            continue;
        };
        for cell in below(&row)
            .into_iter()
            .filter(|node| is(node, &["td", "th"]))
        {
            if !cells.iter().any(|known| Rc::ptr_eq(known, &cell)) {
                cells.push(cell);
            }
        }
    }
    cells.len()
}

fn severity(heading: &str) -> &'static str {
    let heading = heading.to_lowercase();
    let has = |words: [&str; 2]| words.iter().any(|word| heading.contains(word));
    if has(["high", "critical"]) {
        "rc-callout rc-callout-high"
    } else if has(["medium", "contributing"]) {
        "rc-callout rc-callout-medium"
    } else {
        "rc-callout rc-callout-low"
    }
}

/// Whether a heading names a cause, as `RC-1: …`.
fn names_cause(heading: &str) -> bool {
    heading
        .get(..3)
        .is_some_and(|start| start.eq_ignore_ascii_case("rc-"))
        && heading[3..].starts_with(|c: char| c.is_ascii_digit())
}

/// A new `<div>` with a class.
fn division(class: &str) -> Handle {
    let node = Node::new(NodeData::Element {
        name: QualName::new(None, ns!(html), local_name!("div")),
        attrs: vec![].into(),
        template_contents: None.into(),
        mathml_annotation_xml_integration_point: false,
    });
    add_class(&node, class);
    node
}

fn parent(node: &Node) -> Option<Handle> {
    let parent = node.parent.take();
    node.parent.set(parent.clone());
    parent?.upgrade()
}

/// Puts the children `start..end` of a node into a box in their place.
fn enclose(parent: &Handle, start: usize, end: usize, container: &Handle) {
    let inside: Vec<Handle> = parent
        .children
        .borrow_mut()
        .splice(start..end, [Rc::clone(container)])
        .collect();
    for node in &inside {
        node.parent.set(Some(Rc::downgrade(container)));
    }
    container.parent.set(Some(Rc::downgrade(parent)));
    *container.children.borrow_mut() = inside;
}

fn place(parent: &Handle, node: &Handle) -> Option<usize> {
    parent
        .children
        .borrow()
        .iter()
        .position(|child| Rc::ptr_eq(child, node))
}

/// What the report template does to its document in a browser: the first table without a head and
/// with two columns holds the facts of the incident, and each cause gets a box around it.
///
/// Here every table gets a box too, which does the rounding: the engine loses the border at the
/// corners of a table that is rounded and hides what overflows it (fagus 1.5.1).
fn mark_report(html: &str) -> String {
    let document = parse_document(RcDom::default(), html5ever::ParseOpts::default())
        .from_utf8()
        .one(html.as_bytes());
    let elements = below(&document.document);
    let facts = elements.iter().find(|node| {
        is(node, &["table"])
            && !below(node).iter().any(|inner| is(inner, &["thead"]))
            && first_row_cells(node) == 2
    });
    if let Some(table) = facts {
        add_class(table, "meta-table");
    }

    for heading in elements.iter().filter(|node| is(node, &["h3"])) {
        let title = text(heading);
        if !names_cause(&title) {
            continue;
        }
        let Some(parent) = parent(heading) else {
            continue;
        };
        let Some(start) = place(&parent, heading) else {
            continue;
        };
        let end = {
            let siblings = parent.children.borrow();
            siblings[start + 1..]
                .iter()
                .position(|node| is(node, &["h1", "h2", "h3", "h4", "h5", "h6", "hr"]))
                .map_or(siblings.len(), |offset| start + 1 + offset)
        };
        enclose(&parent, start, end, &division(severity(&title)));
    }
    for table in elements.iter().filter(|node| is(node, &["table"])) {
        let is_facts = facts.is_some_and(|facts| Rc::ptr_eq(facts, table));
        let class = if is_facts { "rounded facts" } else { "rounded" };
        if let Some(parent) = parent(table)
            && let Some(at) = place(&parent, table)
        {
            enclose(&parent, at, at + 1, &division(class));
        }
    }

    let mut output = Vec::with_capacity(html.len() + 1024);
    let root: SerializableHandle = document.document.into();
    let written = serialize(&mut output, &root, SerializeOpts::default()).is_ok();
    match String::from_utf8(output) {
        Ok(output) if written => output,
        _ => html.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_title_as_text() {
        let title = "</title><style>body { display: none }</style><title>\"A\" & 'B'";
        for template in [Template::Github, Template::Academic] {
            let html = page("Hello", template, Some(title));
            assert!(html.contains(
                "<title>&lt;/title&gt;&lt;style&gt;body { display: none }&lt;/style&gt;&lt;title&gt;&quot;A&quot; &amp; &#39;B&#39;</title>"
            ));
        }
        let html = page("Hello", Template::Rca, Some(title));
        assert_eq!(html.matches("<title>").count(), 1);
        assert!(!html.contains("<style>body { display: none }"));
    }

    #[test]
    fn a_body_that_looks_like_a_placeholder_stays_text() {
        let html = page("{{body}} {{title}}", Template::Github, Some("{{body}}"));
        assert!(html.contains("<title>{{body}}</title>"));
        assert!(html.contains("<p>{{body}} {{title}}</p>"));
    }

    #[test]
    fn converts_the_markdown_of_github() {
        let html = body(
            "| a | b |\n|---|--:|\n| 1 | ~~2~~ |\n\n- [x] done\n\nhttps://example.com <b>raw</b>",
        );
        for part in [
            "<table>",
            "<del>2</del>",
            "type=\"checkbox\"",
            "<a href=\"https://example.com\">",
            "<b>raw</b>",
        ] {
            assert!(html.contains(part), "{part} in {html}");
        }
    }

    #[test]
    fn marks_the_facts_and_the_causes_of_a_report() {
        let html = page(
            "<table><tr><td>Service</td><td>Search</td></tr></table>\n\n### RC-1: Critical disk\n\nFull.\n\n- a\n\n### RC-2: slow (medium)\n\nLate.\n\n## Next\n\n### Other\n",
            Template::Rca,
            None,
        );
        assert!(html.contains("<table class=\"meta-table\">"), "{html}");
        assert!(
            html.contains("<div class=\"rc-callout rc-callout-high\"><h3>RC-1: Critical disk</h3>")
        );
        assert!(
            html.contains(
                "<div class=\"rc-callout rc-callout-medium\"><h3>RC-2: slow (medium)</h3>"
            )
        );
        assert_eq!(html.matches("class=\"rc-callout ").count(), 2);
        assert!(html.contains("</div><h2>Next</h2>"), "{html}");
    }
}
