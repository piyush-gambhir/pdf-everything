//! The document as a tree, with the rules that apply to each element: enough of the cascade to
//! tell which declarations matter, and what a reader should see.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use html5ever::serialize::{SerializeOpts, serialize};
use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, parse_document};
use markup5ever_rcdom::{Handle, Node, NodeData, RcDom, SerializableHandle};

use super::css::{
    self, Attribute, Combinator, Compound, Declaration, Pseudo, Rule, Selector, Value,
};

pub struct Element {
    pub node: Handle,
    pub parent: Option<usize>,
    /// The element before it in its parent.
    previous: Option<usize>,
    /// The local name, with `svg:` before those of SVG and `math:` before those of MathML.
    pub tag: String,
    /// The place among the elements of its parent, from 1, and how many there are.
    place: (i32, i32),
    /// The declarations that apply, the strongest last.
    pub declarations: Vec<Rc<Declaration>>,
    /// Those of `::before` and `::after`.
    pub generated: Vec<(String, Vec<Rc<Declaration>>)>,
}

/// A stretch of text to replace in a style sheet or a `style` attribute.
pub type Edit = (Range<usize>, String);

/// Where a style sheet stands: a `<style>` element or a `style` attribute.
pub enum Place {
    Sheet(Handle),
    Attribute(Handle),
}

pub struct Styles {
    pub place: Place,
    pub text: String,
    pub edits: Vec<Edit>,
}

pub struct Document {
    dom: RcDom,
    pub doctype: &'static str,
    pub elements: Vec<Element>,
    pub fonts: Vec<Vec<Declaration>>,
    pub pages: Vec<PageRule>,
    pub styles: Vec<Styles>,
    /// Every selector that applies to an element.
    pub selectors: Vec<Selector>,
    pub scripts: usize,
    /// What could not be read.
    pub unread: Vec<(&'static str, String)>,
    /// A selector asks for the ids of elements, which this module adds to find them again.
    pub sees_ids: bool,
    /// A name matched but for its case, which the engine takes for another name.
    other_case: Cell<bool>,
    /// How much of `MOST_WORK` is left.
    work: Cell<usize>,
}

pub struct PageRule {
    pub selector: String,
    pub declarations: Vec<Declaration>,
    pub boxes: Vec<(String, Vec<Declaration>)>,
    /// The entry of `Document::styles` it comes from.
    pub styles: usize,
}

/// More comparisons of selectors with elements than this are not worth the time.
const MOST_WORK: usize = 30_000_000;
/// The same for declarations that apply to elements.
const MOST_DECLARATIONS: usize = 2_000_000;
/// Elements in one another. The parser of a browser stops at 512; documents have about 20.
const DEEPEST: usize = 100;
/// How much is parsed before the next look at the depth, in bytes.
const PART: usize = 1 << 16;

pub fn attribute(node: &Node, name: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|attribute| &*attribute.name.local == name)
            .map(|attribute| attribute.value.to_string()),
        _ => None,
    }
}

fn set_attribute(node: &Node, name: &str, value: &str) {
    if let NodeData::Element { attrs, .. } = &node.data
        && let Some(found) = attrs
            .borrow_mut()
            .iter_mut()
            .find(|attribute| &*attribute.name.local == name)
    {
        found.value = value.into();
    }
}

fn tag(node: &Node) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(match &*name.ns {
            "http://www.w3.org/2000/svg" => format!("svg:{}", name.local),
            "http://www.w3.org/1998/Math/MathML" => format!("math:{}", name.local),
            _ => name.local.to_string(),
        }),
        _ => None,
    }
}

fn text(node: &Node) -> String {
    node.children
        .borrow()
        .iter()
        .filter_map(|child| match &child.data {
            NodeData::Text { contents } => Some(contents.borrow().to_string()),
            _ => None,
        })
        .collect()
}

/// Whether a `media` attribute holds in print; an unclear one is reported.
fn media(node: &Node) -> Option<bool> {
    css::prints(attribute(node, "media").unwrap_or_default().trim())
}

/// Parses HTML; `None` where elements stand in one another deeper than any document needs. The
/// parser looks at every open element for each new one, so it is stopped on the way.
pub fn parse(html: &str) -> Option<RcDom> {
    let mut parser = parse_document(RcDom::default(), ParseOpts::default());
    let mut rest = html.trim_start_matches('\u{FEFF}');
    while !rest.is_empty() {
        let (part, after) = rest.split_at(rest.floor_char_boundary(PART.min(rest.len())));
        parser.process(part.into());
        rest = after;
        let mut open = Rc::clone(&parser.tokenizer.sink.sink.document);
        for depth in 0.. {
            let last = open.children.borrow().last().cloned();
            match last {
                None => break,
                Some(_) if depth > DEEPEST => return None,
                Some(last) => open = last,
            }
        }
    }
    Some(parser.finish())
}

impl Element {
    /// The strongest declaration of a property that applies.
    fn declared(&self, name: &str) -> Option<&Rc<Declaration>> {
        self.declarations
            .iter()
            .rev()
            .find(|declaration| declaration.name == name)
    }

    pub fn keyword(&self, name: &str) -> Option<&str> {
        match self.declared(name)?.values.as_slice() {
            [Value::Ident(keyword)] => Some(keyword),
            _ => None,
        }
    }
}

impl Document {
    pub fn read(html: &str) -> Self {
        let parsed = parse(html);
        let too_deep = parsed.is_none();
        let dom = parsed.unwrap_or_default();
        let mut document = Self {
            doctype: "none",
            elements: Vec::new(),
            fonts: Vec::new(),
            pages: Vec::new(),
            styles: Vec::new(),
            selectors: Vec::new(),
            scripts: 0,
            unread: Vec::new(),
            sees_ids: false,
            other_case: Cell::new(false),
            work: Cell::new(MOST_WORK),
            dom,
        };
        let mut sheets = Vec::new();
        if !too_deep && document.walk(&mut sheets) {
            document.cascade(sheets);
            if document.other_case.get() {
                document
                    .unread
                    .push(("selector_not_verified", "other case".to_owned()));
            }
            if document.work.get() == 0 {
                document
                    .unread
                    .push(("too_complex", "selectors".to_owned()));
            }
        } else {
            document.unread.push(("too_complex", "nesting".to_owned()));
        }
        document
    }

    /// Lists the elements in document order. What has no part in print is taken out. Stops, and says
    /// so, where they are nested too deeply.
    fn walk(&mut self, sheets: &mut Vec<Vec<Rule>>) -> bool {
        let mut waiting = vec![(Rc::clone(&self.dom.document), None, (0, 0), 0)];
        // The last element of each depth so far, to find the one before the next.
        let mut last: Vec<Option<usize>> = vec![None; DEEPEST + 2];
        while let Some((node, parent, place, depth)) = waiting.pop() {
            if depth > DEEPEST {
                return false;
            }
            let mut inside = parent;
            match &node.data {
                NodeData::Doctype {
                    name,
                    public_id,
                    system_id,
                } => {
                    let plain = public_id.is_empty()
                        && (system_id.is_empty() || &**system_id == "about:legacy-compat");
                    self.doctype = if plain && name.eq_ignore_ascii_case("html") {
                        "html"
                    } else {
                        "other"
                    };
                }
                NodeData::Element {
                    template_contents, ..
                } => {
                    let name = tag(&node).unwrap_or_default();
                    if template_contents.borrow().is_some() {
                        self.unread.push(("element_not_verified", name.clone()));
                    }
                    if name == "style" {
                        let index = self.styles.len();
                        let text = text(&node);
                        match css::sheet(&text) {
                            Ok(rules) => sheets.push(rules),
                            Err(what) => self.unread.push(("css_not_read", what)),
                        }
                        self.styles.push(Styles {
                            place: Place::Sheet(Rc::clone(&node)),
                            text,
                            edits: Vec::new(),
                        });
                        debug_assert_eq!(index + 1, self.styles.len());
                    }
                    inside = Some(self.elements.len());
                    let previous = last[depth].replace(self.elements.len());
                    last[depth + 1] = None;
                    self.elements.push(Element {
                        node: Rc::clone(&node),
                        parent,
                        previous,
                        tag: name,
                        place,
                        declarations: Vec::new(),
                        generated: Vec::new(),
                    });
                }
                _ => {}
            }
            self.drop_unprinted(&node);
            let children = node.children.borrow();
            let count = children.iter().filter(|child| tag(child).is_some()).count() as i32;
            let mut number = count + 1;
            for child in children.iter().rev() {
                if tag(child).is_some() {
                    number -= 1;
                }
                waiting.push((Rc::clone(child), inside, (number, count), depth + 1));
            }
        }
        true
    }

    /// Takes children out that Chromium does not use either: scripts, which nothing runs, style
    /// sheets for the screen or in another language, and links that are not style sheets. The
    /// places of the others among their siblings must stay, so they leave an empty script.
    fn drop_unprinted(&mut self, parent: &Handle) {
        let children = parent.children.borrow().clone();
        let mut dropped = Vec::new();
        for (place, child) in children.iter().enumerate() {
            match tag(child).as_deref() {
                Some("script") => {
                    let kind = attribute(child, "type").unwrap_or_default().to_lowercase();
                    let runs = kind.is_empty()
                        || kind == "module"
                        || kind.contains("javascript")
                        || kind.contains("ecmascript");
                    self.scripts += usize::from(runs);
                    child.children.borrow_mut().clear();
                }
                Some("style") => {
                    // Of the sheets with titles a browser takes the first set only.
                    if attribute(child, "title").is_some_and(|title| !title.is_empty()) {
                        self.unread
                            .push(("css_not_read", "titled style sheet".to_owned()));
                    }
                    let kind = attribute(child, "type").unwrap_or_default();
                    let is_css = kind.is_empty() || kind.eq_ignore_ascii_case("text/css");
                    match media(child) {
                        _ if !is_css => child.children.borrow_mut().clear(),
                        Some(true) => {}
                        Some(false) => child.children.borrow_mut().clear(),
                        None => self.unread.push(("media_not_verified", "style".to_owned())),
                    }
                    // Left in place, the engine would read them whatever they say.
                    if let NodeData::Element { attrs, .. } = &child.data {
                        attrs.borrow_mut().retain(|attribute| {
                            !["media", "type"].contains(&&*attribute.name.local)
                        });
                    }
                }
                Some("link") => {
                    let relation = attribute(child, "rel").unwrap_or_default().to_lowercase();
                    let is_sheet = relation
                        .split_ascii_whitespace()
                        .any(|word| word == "stylesheet");
                    if is_sheet && media(child) != Some(false) {
                        self.unread
                            .push(("element_not_verified", "link stylesheet".to_owned()));
                    } else if self.in_head(parent) {
                        dropped.push(place);
                    }
                }
                _ => {}
            }
        }
        if !dropped.is_empty() {
            let mut dropped = dropped.into_iter().peekable();
            let mut place = 0;
            parent.children.borrow_mut().retain(|_| {
                place += 1;
                dropped.next_if_eq(&(place - 1)).is_none()
            });
        }
    }

    fn in_head(&self, node: &Node) -> bool {
        tag(node).as_deref() == Some("head")
    }

    fn cascade(&mut self, sheets: Vec<Vec<Rule>>) {
        struct Applied {
            strength: (bool, bool, (usize, usize, usize), usize),
            declaration: Rc<Declaration>,
        }
        let mut applied: HashMap<(usize, Option<String>), Vec<Applied>> = HashMap::new();
        let mut order = 0;
        let mut declared = 0;
        for (index, rules) in sheets.into_iter().enumerate() {
            let mut waiting: Vec<Rule> = rules.into_iter().rev().collect();
            while let Some(rule) = waiting.pop() {
                match rule {
                    Rule::Media(inner) => waiting.extend(inner.into_iter().rev()),
                    Rule::Screen(range) => self.styles[index].edits.push((range, String::new())),
                    Rule::FontFace(declarations) => self.fonts.push(declarations),
                    Rule::Page {
                        selector,
                        declarations,
                        boxes,
                    } => self.pages.push(PageRule {
                        selector,
                        declarations,
                        boxes,
                        styles: index,
                    }),
                    Rule::Style {
                        selectors,
                        declarations,
                    } => {
                        order += 1;
                        let declarations: Vec<_> = declarations.into_iter().map(Rc::new).collect();
                        for selector in selectors {
                            self.sees_ids |= selector.compounds.iter().any(|(_, compound)| {
                                compound.attributes.iter().any(|(name, _)| name == "id")
                            });
                            if self.work.get() == 0 {
                                return;
                            }
                            let mut any = false;
                            for element in 0..self.elements.len() {
                                if !self.matches(element, &selector, selector.compounds.len()) {
                                    continue;
                                }
                                any = true;
                                declared += declarations.len();
                                if declared > MOST_DECLARATIONS {
                                    self.work.set(0);
                                    return;
                                }
                                applied
                                    .entry((element, selector.pseudo_element.clone()))
                                    .or_default()
                                    .extend(declarations.iter().map(|declaration| Applied {
                                        strength: (
                                            declaration.important,
                                            false,
                                            selector.specificity(),
                                            order,
                                        ),
                                        declaration: Rc::clone(declaration),
                                    }));
                            }
                            // One that this module does not understand never applies here, but
                            // may in Chromium.
                            let unclear = selector.compounds.iter().any(|(_, compound)| {
                                compound
                                    .pseudo_classes
                                    .iter()
                                    .any(|pseudo| matches!(pseudo, Pseudo::Other(_)))
                                    || compound
                                        .attributes
                                        .iter()
                                        .any(|(_, test)| *test == Attribute::Other)
                            });
                            if any || unclear {
                                self.selectors.push(selector);
                            }
                        }
                    }
                }
            }
        }
        for index in 0..self.elements.len() {
            let node = Rc::clone(&self.elements[index].node);
            let Some(text) = attribute(&node, "style") else {
                continue;
            };
            match css::inline(&text) {
                Ok(declarations) => {
                    applied
                        .entry((index, None))
                        .or_default()
                        .extend(declarations.into_iter().map(|declaration| Applied {
                            strength: (declaration.important, true, (0, 0, 0), usize::MAX),
                            declaration: Rc::new(declaration),
                        }));
                }
                Err(what) => self.unread.push(("css_not_read", what)),
            }
            self.styles.push(Styles {
                place: Place::Attribute(node),
                text,
                edits: Vec::new(),
            });
        }
        for ((element, pseudo), mut found) in applied {
            found.sort_by_key(|one| one.strength);
            let declarations = found.into_iter().map(|one| one.declaration).collect();
            match pseudo {
                None => self.elements[element].declarations = declarations,
                Some(name) => self.elements[element].generated.push((name, declarations)),
            }
        }
    }

    /// Whether the first `count` parts of a selector match an element.
    fn matches(&self, element: usize, selector: &Selector, count: usize) -> bool {
        let Some(left) = self.work.get().checked_sub(1) else {
            return false;
        };
        self.work.set(left);
        let (combinator, compound) = &selector.compounds[count - 1];
        if !self.is(element, compound) {
            return false;
        }
        if count == 1 {
            return true;
        }
        let parent = self.elements[element].parent;
        match combinator {
            Combinator::Child => {
                parent.is_some_and(|parent| self.matches(parent, selector, count - 1))
            }
            Combinator::Descendant => {
                let mut next = parent;
                while let Some(ancestor) = next {
                    if self.matches(ancestor, selector, count - 1) {
                        return true;
                    }
                    next = self.elements[ancestor].parent;
                }
                false
            }
            Combinator::Next => self.elements[element]
                .previous
                .is_some_and(|earlier| self.matches(earlier, selector, count - 1)),
            Combinator::Later => {
                let mut next = self.elements[element].previous;
                while let Some(earlier) = next {
                    if self.matches(earlier, selector, count - 1) {
                        return true;
                    }
                    next = self.elements[earlier].previous;
                }
                false
            }
        }
    }

    fn is(&self, element: usize, compound: &Compound) -> bool {
        let element = &self.elements[element];
        let local = element.tag.rsplit(':').next().unwrap_or_default();
        if compound
            .tag
            .as_ref()
            .is_some_and(|tag| !tag.eq_ignore_ascii_case(local))
        {
            return false;
        }
        let NodeData::Element { attrs, .. } = &element.node.data else {
            return false;
        };
        let attributes = attrs.borrow();
        let value = |name: &str| {
            attributes
                .iter()
                .find(|attribute| (*attribute.name.local).eq_ignore_ascii_case(name))
                .map(|attribute| &*attribute.value)
        };
        let same = |a: &str, b: &str| {
            // Without a doctype, classes and ids match in any case, and so do the values of some
            // attributes. The engine looks for the very name.
            let folded = a != b && a.eq_ignore_ascii_case(b);
            if folded {
                self.other_case.set(true);
            }
            a == b || (folded && self.doctype != "html")
        };
        let (number, count) = element.place;
        compound
            .ids
            .iter()
            .all(|id| value("id").is_some_and(|own| same(own, id)))
            && compound.classes.iter().all(|class| {
                value("class")
                    .is_some_and(|own| own.split_ascii_whitespace().any(|one| same(one, class)))
            })
            && compound.attributes.iter().all(|(name, test)| match test {
                Attribute::Present => value(name).is_some(),
                Attribute::Equal(wanted) => value(name).is_some_and(|own| same(own, wanted)),
                Attribute::Other => false,
            })
            && compound.pseudo_classes.iter().all(|pseudo| match pseudo {
                Pseudo::FirstChild => number == 1,
                Pseudo::LastChild => number == count,
                Pseudo::OnlyChild => count == 1,
                Pseudo::Root => element.parent.is_none(),
                Pseudo::Nth(a, b) => {
                    let rest = number - b;
                    if *a == 0 {
                        rest == 0
                    } else {
                        rest % a == 0 && rest / a >= 0
                    }
                }
                Pseudo::Other(_) => false,
            })
    }

    /// The style sheets of the document, but for the `style` attributes.
    pub fn sheets(&self) -> impl Iterator<Item = &str> {
        self.styles
            .iter()
            .filter(|styles| matches!(styles.place, Place::Sheet(_)))
            .map(|styles| styles.text.as_str())
    }

    /// The names of the attributes that selectors ask for.
    pub fn attributes_asked_for(&self) -> std::collections::HashSet<&str> {
        self.selectors
            .iter()
            .flat_map(|selector| &selector.compounds)
            .flat_map(|(_, compound)| &compound.attributes)
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// Whether a selector may ask for a class. One that none asks for changes nothing.
    pub fn asks_for_class(&self, class: &str) -> bool {
        self.selectors
            .iter()
            .flat_map(|selector| &selector.compounds)
            .any(|(_, compound)| {
                compound
                    .classes
                    .iter()
                    .any(|one| one.eq_ignore_ascii_case(class))
                    || compound
                        .pseudo_classes
                        .iter()
                        .any(|one| matches!(one, super::css::Pseudo::Other(_)))
            })
    }

    /// The text directly inside an element.
    pub fn text(&self, element: usize) -> String {
        text(&self.elements[element].node)
    }

    pub fn set_attribute(&self, element: usize, name: &str, value: &str) {
        set_attribute(&self.elements[element].node, name, value);
    }

    /// Gives an element an id, by which the engine tells where it is, and returns it.
    pub fn name(&self, element: usize) -> String {
        let node = &self.elements[element].node;
        if let Some(id) = attribute(node, "id").filter(|id| !id.is_empty()) {
            return id;
        }
        let id = format!("pdf-maker-{element}");
        if let NodeData::Element { attrs, .. } = &node.data {
            let mut attributes = attrs.borrow_mut();
            attributes.retain(|attribute| &*attribute.name.local != "id");
            attributes.push(html5ever::Attribute {
                name: html5ever::QualName::new(
                    None,
                    html5ever::ns!(),
                    html5ever::local_name!("id"),
                ),
                value: id.as_str().into(),
            });
        }
        id
    }

    /// The document with the edits made, and the style sheet `head` as the first thing in it.
    pub fn write(mut self, head: &str) -> std::io::Result<String> {
        for styles in &mut self.styles {
            if styles.edits.is_empty() {
                continue;
            }
            styles.edits.sort_by_key(|(range, _)| range.start);
            styles
                .edits
                .dedup_by(|later, earlier| later.0.start < earlier.0.end || later.0 == earlier.0);
            let mut text = String::with_capacity(styles.text.len());
            let mut end = 0;
            for (range, new) in &styles.edits {
                text.push_str(&styles.text[end..range.start]);
                text.push_str(new);
                end = range.end;
            }
            text.push_str(&styles.text[end..]);
            match &styles.place {
                Place::Attribute(node) => set_attribute(node, "style", &text),
                Place::Sheet(node) => {
                    *node.children.borrow_mut() = vec![Node::new(NodeData::Text {
                        contents: std::cell::RefCell::new(text.as_str().into()),
                    })];
                }
            }
        }
        // The parser drops a line break at the start of `<pre>`; one that is left was the second.
        for element in &self.elements {
            if element.tag == "pre"
                && let Some(first) = element.node.children.borrow().first()
                && let NodeData::Text { contents } = &first.data
                && contents.borrow().starts_with('\n')
            {
                let doubled = format!("\n{}", contents.borrow());
                *contents.borrow_mut() = doubled.as_str().into();
            }
        }
        // The line break at the end of a block is no line of its own. The engine takes it for one
        // when it counts what is left for the next page (fagus 1.5.1).
        for element in self.elements.iter().filter(|one| one.tag == "pre") {
            let mut last = Rc::clone(&element.node);
            while let Some(next) = { last.children.borrow().last().cloned() } {
                last = next;
            }
            if let NodeData::Text { contents } = &last.data {
                let shorter = contents.borrow().strip_suffix('\n').map(str::to_owned);
                if let Some(shorter) = shorter.filter(|text| !text.is_empty()) {
                    *contents.borrow_mut() = shorter.as_str().into();
                }
            }
        }
        // Every parsed document has a head.
        let first = self
            .elements
            .iter()
            .find(|element| element.tag == "head")
            .ok_or_else(|| std::io::Error::other("no head"))?;
        let style = Node::new(NodeData::Element {
            name: html5ever::QualName::new(
                None,
                html5ever::ns!(html),
                html5ever::local_name!("style"),
            ),
            attrs: vec![].into(),
            template_contents: None.into(),
            mathml_annotation_xml_integration_point: false,
        });
        style.children.borrow_mut().push(Node::new(NodeData::Text {
            contents: std::cell::RefCell::new(head.into()),
        }));
        first.node.children.borrow_mut().insert(0, style);
        let mut output = Vec::new();
        let root: SerializableHandle = Rc::clone(&self.dom.document).into();
        serialize(&mut output, &root, SerializeOpts::default())?;
        String::from_utf8(output).map_err(std::io::Error::other)
    }
}
