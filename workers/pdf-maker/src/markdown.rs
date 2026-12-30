//! Markdown to HTML in the templates of pdf-worker.

use std::rc::Rc;

use html5ever::serialize::{SerializeOpts, serialize};
use html5ever::{Attribute, LocalName, QualName, local_name, ns};
use markup5ever_rcdom::{Handle, Node, NodeData, SerializableHandle};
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
    let html = comrak::markdown_to_html(markdown, &options);
    // `marked` puts the box of a task into the first paragraph of its item.
    [" checked=\"\"", ""].iter().fold(html, |html, checked| {
        let input = format!("<input type=\"checkbox\"{checked} disabled=\"\" /> ");
        html.replace(&format!("{input}\n<p>"), &format!("<p>{input}"))
    })
}

/// A line without the quotes and list markers it starts with, and whether it had markers.
fn content(line: &str) -> (&str, bool) {
    let mut rest = line.trim_start();
    let mut item = false;
    loop {
        if let Some(quoted) = rest.strip_prefix('>') {
            rest = quoted.trim_start();
            continue;
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let sign = if digits == 0 {
            rest.starts_with(['-', '*', '+'])
        } else {
            rest[digits..].starts_with(['.', ')'])
        };
        let after = rest.get(digits + 1..).unwrap_or_default();
        if !sign || !(after.is_empty() || after.starts_with([' ', '\t'])) {
            return (rest, item);
        }
        rest = after.trim_start();
        item = true;
    }
}

/// Whether a line defines the address of a link, as `[name]: address`.
fn defines(line: &str) -> bool {
    content(line).0.strip_prefix('[').is_some_and(|rest| {
        rest.find(']')
            .is_some_and(|end| end > 0 && rest[end + 1..].starts_with(':'))
    })
}

/// What a Markdown document holds that `marked`, which made the pages until now, reads in another
/// way than the parser here. Found by giving both some 100,000 texts, of which
/// `fidelity/markdown.json` keeps a share.
fn differs(markdown: &str, html: &str) -> Option<&'static str> {
    let mut previous = "";
    // Whether the block so far is more than a paragraph.
    let mut special = false;
    let mut lines = markdown.lines().peekable();
    while let Some(line) = lines.next() {
        let next = lines.peek().copied().unwrap_or_default();
        let (inside, item) = content(line);
        if defines(line) {
            let alone = |line: &str| line.trim().is_empty() || defines(line);
            let plain = line
                .strip_prefix('[')
                .and_then(|rest| rest.split_once("]: "))
                .is_some_and(|(name, address)| {
                    name.len() > 1
                        && !name.contains(char::is_whitespace)
                        && !address.is_empty()
                        && !address.contains(|c: char| c.is_whitespace() || "<>".contains(c))
                });
            if !plain || !alone(previous) || !alone(next) {
                return Some("link definition");
            }
        }
        if item && matches!(inside.trim_end(), "[ ]" | "[x]" | "[X]") {
            return Some("empty task");
        }
        let start = &line[..line.len() - inside.len()];
        if (inside.is_empty() || !start.trim().is_empty()) && start.contains('\t') {
            return Some("tab");
        }
        let tag = inside.starts_with('<');
        if item
            && ((tag && inside.trim_end().ends_with('>'))
                || (inside.len() > 2 && inside.trim_matches([' ', '-', '*', '_']).is_empty()))
        {
            return Some("block in list");
        }
        if line.trim().is_empty() {
            special = false;
        } else if tag && special {
            return Some("tag after block");
        } else {
            special |= item || line.contains('|') || line.trim_start().starts_with('>');
        }
        previous = line;
    }

    // The rest is seen best in what came out: signs of Markdown that stayed text.
    let mut list = 0_usize;
    let mut code = 0_usize;
    let mut line_starts = true;
    let mut tildes = 0;
    let mut before = "";
    for part in html.split_inclusive('>') {
        let (text, tag) = part.rfind('<').map_or((part, ""), |at| part.split_at(at));
        if code == 0 {
            let emphasis = |tag: &str| matches!(tag, "<em>" | "<strong>");
            if text.contains("**")
                || (text.ends_with('*') && emphasis(tag))
                || (text.starts_with('*') && matches!(before, "</em>" | "</strong>"))
            {
                return Some("emphasis");
            }
            // One alone is a word for "about". Two may strike out what is between them.
            tildes += text.matches('~').count();
            if tildes > 1 {
                return Some("strikethrough");
            }
            for (at, line) in text.split('\n').enumerate() {
                if (at > 0 || line_starts) && line.trim_start().starts_with('|') {
                    return Some("table");
                }
            }
        }
        match tag {
            "<li>" => list += 1,
            "</li>" => list = list.saturating_sub(1),
            "</code>" => code = code.saturating_sub(1),
            _ if tag == "<code>" || tag.starts_with("<code ") => code += 1,
            "<table>" if list > 0 => return Some("table in list"),
            _ => {}
        }
        line_starts = true;
        before = tag;
    }
    None
}

/// The whole page of a Markdown document, or what in it is not certain to be read as before.
pub fn page(
    markdown: &str,
    template: Template,
    title: Option<&str>,
) -> Result<String, &'static str> {
    // As `marked` does first.
    let markdown = &markdown.replace("\r\n", "\n").replace('\r', "\n");
    let body = body(markdown);
    if let Some(what) = differs(markdown, &body) {
        return Err(what);
    }
    let (head, rest) = template
        .page()
        .split_once("{{title}}")
        .expect("a template has a title");
    let (style, foot) = rest.split_once("{{body}}").expect("a template has a body");
    let html = [
        head,
        &escape(title.unwrap_or("Document")),
        style,
        &body,
        foot,
    ]
    .concat();
    match template {
        Template::Rca => mark_report(&html),
        _ => Ok(html),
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

/// Puts nodes into a box, which the caller puts in their place.
fn enclose(inside: Vec<Handle>, container: &Handle) {
    for node in &inside {
        node.parent.set(Some(Rc::downgrade(container)));
    }
    *container.children.borrow_mut() = inside;
}

/// Puts a box around each cause among the children of a node: from its heading to the next one.
fn enclose_causes(node: &Handle) {
    let is_cause = |child: &Handle| is(child, &["h3"]) && names_cause(&text(child));
    if !node.children.borrow().iter().any(is_cause) {
        return;
    }
    let children = std::mem::take(&mut *node.children.borrow_mut());
    let mut new: Vec<Handle> = Vec::with_capacity(children.len());
    let mut cause: Option<(Handle, Vec<Handle>)> = None;
    let close = |cause: &mut Option<(Handle, Vec<Handle>)>, new: &mut Vec<Handle>| {
        if let Some((container, inside)) = cause.take() {
            container.parent.set(Some(Rc::downgrade(node)));
            enclose(inside, &container);
            new.push(container);
        }
    };
    for child in children {
        if is(&child, &["h1", "h2", "h3", "h4", "h5", "h6", "hr"]) {
            close(&mut cause, &mut new);
        }
        if is_cause(&child) {
            cause = Some((division(severity(&text(&child))), Vec::new()));
        }
        match &mut cause {
            Some((_, inside)) => inside.push(child),
            None => new.push(child),
        }
    }
    close(&mut cause, &mut new);
    *node.children.borrow_mut() = new;
}

/// Whether elements stand in one another deeper than any document needs.
fn too_deep(document: &Handle) -> bool {
    let mut waiting = vec![(Rc::clone(document), 0)];
    while let Some((node, depth)) = waiting.pop() {
        if depth > 100 {
            return true;
        }
        waiting.extend(
            node.children
                .borrow()
                .iter()
                .map(|child| (Rc::clone(child), depth + 1)),
        );
    }
    false
}

/// What the report template does to its document in a browser: the first table without a head and
/// with two columns holds the facts of the incident, and each cause gets a box around it.
///
/// Here every table gets a box too, which does the rounding: the engine loses the border at the
/// corners of a table that is rounded and hides what overflows it (fagus 1.5.1).
fn mark_report(html: &str) -> Result<String, &'static str> {
    let document = crate::render::document::parse(html).ok_or("nesting")?;
    if too_deep(&document.document) {
        return Err("nesting");
    }
    let elements = below(&document.document);
    let facts = elements.iter().find(|node| {
        is(node, &["table"])
            && !below(node).iter().any(|inner| is(inner, &["thead"]))
            && first_row_cells(node) == 2
    });
    if let Some(table) = facts {
        add_class(table, "meta-table");
    }

    for node in std::iter::once(&document.document).chain(&elements) {
        enclose_causes(node);
    }
    // Again, with the boxes around the causes: they have tables in them.
    for node in std::iter::once(&document.document).chain(&below(&document.document)) {
        for child in node.children.borrow_mut().iter_mut() {
            if !is(child, &["table"]) {
                continue;
            }
            let is_facts = facts.is_some_and(|facts| Rc::ptr_eq(facts, child));
            let container = division(if is_facts { "rounded facts" } else { "rounded" });
            container.parent.set(Some(Rc::downgrade(node)));
            let table = std::mem::replace(child, Rc::clone(&container));
            enclose(vec![table], &container);
        }
    }

    let mut output = Vec::with_capacity(html.len() + 1024);
    let root: SerializableHandle = document.document.into();
    let written = serialize(&mut output, &root, SerializeOpts::default()).is_ok();
    match String::from_utf8(output) {
        Ok(output) if written => Ok(output),
        _ => Err("serializing"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_title_as_text() {
        let title = "</title><style>body { display: none }</style><title>\"A\" & 'B'";
        for template in [Template::Github, Template::Academic] {
            let html = page("Hello", template, Some(title)).unwrap();
            assert!(html.contains(
                "<title>&lt;/title&gt;&lt;style&gt;body { display: none }&lt;/style&gt;&lt;title&gt;&quot;A&quot; &amp; &#39;B&#39;</title>"
            ));
        }
        let html = page("Hello", Template::Rca, Some(title)).unwrap();
        assert_eq!(html.matches("<title>").count(), 1);
        assert!(!html.contains("<style>body { display: none }"));
    }

    #[test]
    fn a_body_that_looks_like_a_placeholder_stays_text() {
        let html = page("{{body}} {{title}}", Template::Github, Some("{{body}}")).unwrap();
        assert!(html.contains("<title>{{body}}</title>"));
        assert!(html.contains("<p>{{body}} {{title}}</p>"));
    }

    /// Of each text in the file `marked` made the HTML beside it. Tags, attributes and words are
    /// compared, without the space between them.
    #[test]
    fn reads_markdown_as_marked_does_or_refuses_it() {
        #[derive(Deserialize)]
        struct Case {
            markdown: String,
            marked: String,
        }
        fn shape(html: &str) -> Vec<String> {
            let document = crate::render::document::parse(html).unwrap();
            let mut shape = Vec::new();
            let mut waiting = vec![(document.document, false)];
            while let Some((node, code)) = waiting.pop() {
                match &node.data {
                    NodeData::Text { contents } => {
                        let text = contents.borrow();
                        shape.extend(if code {
                            vec![text.to_string()]
                        } else {
                            text.split_whitespace().map(str::to_owned).collect()
                        });
                    }
                    NodeData::Element { name, attrs, .. } => {
                        let mut attributes: Vec<String> = attrs
                            .borrow()
                            .iter()
                            .map(|a| format!(" {}={}", a.name.local, a.value))
                            .collect();
                        attributes.sort();
                        shape.push(format!("<{}{}>", name.local, attributes.concat()));
                    }
                    _ => {}
                }
                let code = code || is(&node, &["pre"]);
                let end = name(&node).map(|name| format!("</{name}>"));
                if let Some(end) = end {
                    waiting.push((
                        Node::new(NodeData::Text {
                            contents: std::cell::RefCell::new(end.into()),
                        }),
                        true,
                    ));
                }
                waiting.extend(
                    node.children
                        .borrow()
                        .iter()
                        .rev()
                        .map(|child| (Rc::clone(child), code)),
                );
            }
            shape
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../fidelity/markdown.json")).unwrap();
        let mut read = 0;
        for case in &cases {
            let html = body(&case.markdown);
            if differs(&case.markdown, &html).is_none() {
                read += 1;
                assert_eq!(shape(&html), shape(&case.marked), "{:?}", case.markdown);
            }
        }
        assert!(read * 3 > cases.len(), "only {read} of {}", cases.len());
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
            "<table><tr><td>Service</td><td>Search</td></tr></table>\n\n### RC-1: Critical disk\n\nFull.\n\n| a |\n|---|\n| 1 |\n\n### RC-2: slow (medium)\n\nLate.\n\n## Next\n\n### Other\n",
            Template::Rca,
            None,
        )
        .unwrap();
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
        assert!(html.contains("<div class=\"rounded\"><table>"), "{html}");
        assert!(html.contains("</div><h2>Next</h2>"), "{html}");
    }
}
