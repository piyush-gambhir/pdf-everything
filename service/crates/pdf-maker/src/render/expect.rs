//! What a reader must see of a document: for each element its own text, marker and image. The
//! finished PDF is held against it (`proof`).

use markup5ever_rcdom::NodeData;

use super::css::{Declaration, Value};
use super::document::{Document, Element, attribute};
use super::image;

/// A piece of the text of an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// The value of a counter: digits that only the layout knows.
    Number,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Marker {
    #[default]
    None,
    Bullet,
    Number(i64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Picture {
    #[default]
    None,
    Raster,
    /// Something of it must be seen.
    Drawing,
    /// It is on the network: nothing, or its other text.
    Missing(String),
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    /// The id by which the engine says where it is.
    pub id: String,
    /// How many elements it stands in.
    pub depth: usize,
    pub text: Vec<Piece>,
    /// Its case is that of `text-transform: capitalize`, which is not repeated here.
    pub any_case: bool,
    pub marker: Marker,
    /// The list whose items stand directly in this element.
    pub is_list: bool,
    /// It is shown in full on each page it is on: in a table head, or fixed.
    pub repeats: bool,
    pub picture: Picture,
    pub hidden: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Case {
    #[default]
    Kept,
    Upper,
    Lower,
    Capital,
}

#[derive(Clone, Default)]
struct State {
    hidden: bool,
    repeats: bool,
    case: Case,
    /// `list-style-type`, where it is set.
    marker: Option<String>,
    no_size: bool,
}

fn last<'a>(declarations: &'a [std::rc::Rc<Declaration>], name: &str) -> Option<&'a [Value]> {
    declarations
        .iter()
        .rev()
        .find(|declaration| declaration.name == name)
        .map(|declaration| declaration.values.as_slice())
}

fn cased(text: &str, case: Case) -> String {
    match case {
        Case::Upper => text.to_uppercase(),
        Case::Lower => text.to_lowercase(),
        Case::Kept | Case::Capital => text.to_owned(),
    }
}

/// The text of generated content; an error where it is not known.
fn generated(element: &Element, name: &str, case: Case) -> Result<Vec<Piece>, &'static str> {
    let Some((_, declarations)) = element.generated.iter().find(|(one, _)| one == name) else {
        return Ok(Vec::new());
    };
    let Some(values) = last(declarations, "content") else {
        return Ok(Vec::new());
    };
    if matches!(last(declarations, "display"), Some([Value::Ident(word)]) if word == "none") {
        return Ok(Vec::new());
    }
    let case = match last(declarations, "text-transform") {
        None => case,
        Some([Value::Ident(word)]) if word == "none" => Case::Kept,
        Some([Value::Ident(word)]) if word == "uppercase" => Case::Upper,
        Some([Value::Ident(word)]) if word == "lowercase" => Case::Lower,
        Some(_) => return Err("generated content"),
    };
    let mut pieces = Vec::new();
    for value in values {
        match value {
            Value::Text(text) => pieces.push(Piece::Text(cased(text, case))),
            Value::Ident(word) if word == "none" || word == "normal" => return Ok(Vec::new()),
            Value::Function(name, inner) => match (name.as_str(), inner.as_slice()) {
                ("attr", [Value::Ident(name)]) => pieces.push(Piece::Text(cased(
                    &attribute(&element.node, name).unwrap_or_default(),
                    case,
                ))),
                // The number of the page is only known in the margins of pages.
                ("counter", [Value::Ident(name)]) if name != "page" && name != "pages" => {
                    pieces.push(Piece::Number);
                }
                _ => return Err("generated content"),
            },
            _ => return Err("generated content"),
        }
    }
    Ok(pieces)
}

/// The number of an item in its list, where the list counts plainly.
fn number(document: &Document, item: usize) -> Option<i64> {
    let list = document.elements[item].parent?;
    let node = &document.elements[list].node;
    if attribute(node, "reversed").is_some() {
        return None;
    }
    let mut next = match attribute(node, "start") {
        Some(start) => start.trim().parse().ok()?,
        None => 1,
    };
    for (index, element) in document.elements.iter().enumerate().skip(list) {
        if element.parent != Some(list) || element.tag != "li" {
            continue;
        }
        if let Some(value) = attribute(&element.node, "value") {
            next = value.trim().parse().ok()?;
        }
        if index == item {
            return Some(next);
        }
        next += 1;
    }
    None
}

/// Every element of the document in its order, or what cannot be told in advance.
pub fn nodes(document: &Document) -> Result<Vec<Node>, &'static str> {
    let mut states: Vec<State> = Vec::with_capacity(document.elements.len());
    let mut nodes: Vec<Node> = Vec::with_capacity(document.elements.len());
    // The number of the last item of each list.
    let mut numbers: std::collections::HashMap<usize, i64> = std::collections::HashMap::new();
    for (index, element) in document.elements.iter().enumerate() {
        let mut state = element
            .parent
            .map_or_else(State::default, |parent| states[parent].clone());
        let tag = element.tag.as_str();
        let keyword = |name: &str| element.keyword(name);
        state.hidden |= matches!(tag, "head" | "title" | "style" | "script" | "meta" | "base")
            || keyword("display") == Some("none");
        state.repeats |= matches!(tag, "thead" | "tfoot") || keyword("position") == Some("fixed");
        match keyword("text-transform") {
            Some("uppercase") => state.case = Case::Upper,
            Some("lowercase") => state.case = Case::Lower,
            Some("capitalize") => state.case = Case::Capital,
            Some("none") => state.case = Case::Kept,
            _ => {}
        }
        if let Some(size) = last(&element.declarations, "font-size") {
            state.no_size =
                matches!(size, [Value::Length(size, _) | Value::Number(size)] if *size == 0.0);
        }
        match tag {
            "ul" => state.marker = Some("disc".to_owned()),
            "ol" => {
                state.marker = Some(match attribute(&element.node, "type").as_deref() {
                    None | Some("1") => "decimal".to_owned(),
                    Some(_) => "other".to_owned(),
                });
            }
            _ => {}
        }
        for name in ["list-style", "list-style-type"] {
            for value in last(&element.declarations, name).unwrap_or_default() {
                match value {
                    Value::Ident(word) if word == "inside" || word == "outside" => {}
                    Value::Ident(word) => state.marker = Some(word.clone()),
                    _ => state.marker = Some("other".to_owned()),
                }
            }
        }

        let mut node = Node {
            id: document.name(index),
            depth: element.parent.map_or(0, |parent| nodes[parent].depth + 1),
            hidden: state.hidden,
            repeats: state.repeats,
            any_case: state.case == Case::Capital,
            is_list: matches!(tag, "ul" | "ol"),
            ..Node::default()
        };
        if !state.hidden {
            if !state.no_size {
                let quotes = tag == "q" && element.generated.is_empty();
                if quotes {
                    node.text.push(Piece::Text("“".to_owned()));
                }
                node.text.extend(generated(element, "before", state.case)?);
                for child in element.node.children.borrow().iter() {
                    if let NodeData::Text { contents } = &child.data {
                        node.text
                            .push(Piece::Text(cased(&contents.borrow(), state.case)));
                    }
                }
                node.text.extend(generated(element, "after", state.case)?);
                if quotes {
                    node.text.push(Piece::Text("”".to_owned()));
                }
            }
            match tag {
                "svg:svg" => node.picture = Picture::Drawing,
                "img" => {
                    let source = attribute(&element.node, "src").unwrap_or_default();
                    node.picture = match image::kind(&source).as_str() {
                        "network" => {
                            Picture::Missing(attribute(&element.node, "alt").unwrap_or_default())
                        }
                        "svg" => Picture::Drawing,
                        _ => Picture::Raster,
                    };
                }
                "li" if !matches!(keyword("display"), Some(display) if display != "list-item") => {
                    node.marker = match state.marker.as_deref() {
                        Some("none") => Marker::None,
                        Some("disc" | "circle" | "square") => Marker::Bullet,
                        Some("decimal") => {
                            let list = element.parent.unwrap_or_default();
                            let number = match numbers.get(&list) {
                                Some(before) if attribute(&element.node, "value").is_none() => {
                                    before + 1
                                }
                                _ => number(document, index).ok_or("list marker")?,
                            };
                            numbers.insert(list, number);
                            Marker::Number(number)
                        }
                        _ => return Err("list marker"),
                    };
                }
                _ => {}
            }
        }
        nodes.push(node);
        states.push(state);
    }
    Ok(nodes)
}

/// A part of a text in the margin of a page.
#[derive(Clone, Debug)]
enum MarginPart {
    Text(String),
    Page,
    Pages,
}

/// The texts in the margins of pages: the selector and the name of the box, and the text.
#[derive(Debug, Default)]
pub struct Margins(Vec<(String, String, Vec<MarginPart>)>);

impl Margins {
    pub fn of(document: &Document) -> Result<Self, &'static str> {
        let mut found = Vec::new();
        for page in &document.pages {
            for (name, declarations) in &page.boxes {
                let content = declarations
                    .iter()
                    .rev()
                    .find(|declaration| declaration.name == "content");
                let mut parts = Vec::new();
                for value in content.map(|one| one.values.as_slice()).unwrap_or_default() {
                    match value {
                        Value::Text(text) => parts.push(MarginPart::Text(text.clone())),
                        Value::Ident(word) if word == "none" || word == "normal" => {}
                        Value::Function(name, inner) if name == "counter" => match inner.as_slice()
                        {
                            [Value::Ident(name)] if name == "page" => parts.push(MarginPart::Page),
                            [Value::Ident(name)] if name == "pages" => {
                                parts.push(MarginPart::Pages)
                            }
                            _ => return Err("page margin"),
                        },
                        _ => return Err("page margin"),
                    }
                }
                found.push((page.selector.clone(), name.clone(), parts));
            }
        }
        Ok(Self(found))
    }

    /// The texts on a page, counted from 1.
    pub fn on(&self, page: usize, pages: usize) -> Vec<String> {
        let rank = |selector: &str| match selector {
            "" => Some(0),
            ":left" if page.is_multiple_of(2) => Some(1),
            ":right" if !page.is_multiple_of(2) => Some(1),
            ":first" if page == 1 => Some(2),
            _ => None,
        };
        let mut boxes: std::collections::BTreeMap<&str, (i32, &[MarginPart])> =
            std::collections::BTreeMap::new();
        for (selector, name, parts) in &self.0 {
            if let Some(rank) = rank(selector)
                && boxes
                    .get(name.as_str())
                    .is_none_or(|(other, _)| *other <= rank)
            {
                boxes.insert(name, (rank, parts));
            }
        }
        boxes
            .into_values()
            .map(|(_, parts)| {
                parts
                    .iter()
                    .map(|part| match part {
                        MarginPart::Text(text) => text.clone(),
                        MarginPart::Page => page.to_string(),
                        MarginPart::Pages => pages.to_string(),
                    })
                    .collect()
            })
            .filter(|text: &String| !text.trim().is_empty())
            .collect()
    }
}
