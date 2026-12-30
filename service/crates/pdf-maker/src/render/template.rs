//! Templates that are proven. Single features that work say little about a page made of many of
//! them, so a document is only drawn when it is built like documents that were compared with
//! Chromium: the same style sheets, elements of the same kinds in the same order, and nothing
//! longer, in another script or on more pages than there.
//!
//! `fidelity/prove.py` makes a template file from samples. It holds no text of them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use markup5ever_rcdom::NodeData;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::document::Document;
use super::{Note, image, names, text};
use crate::options::PageOptions;

/// Goes up with each change of this module, `document`, `survey` or `mod` that makes another PDF
/// of the same document. The proofs of before then no longer count.
const RENDERER: u32 = 10;

/// What a proof is about besides the documents.
pub fn engine() -> String {
    let fonts = Sha256::digest(include_bytes!("../../../../fonts/SHA256SUMS"));
    format!(
        "fagus 1.5.1 1e1286d; fonts {}; renderer {RENDERER}",
        hex(&fonts[..6])
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Stands for text among the children of an element, for its start and its end.
const TEXT: i32 = -1;
const EDGE: i32 = -2;

/// What was seen of the text directly in the elements of a kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Texts {
    /// The longest stretch without a place to break, and the longest text, in letters.
    pub word: usize,
    pub length: usize,
    pub scripts: BTreeSet<String>,
}

/// A kind of element: its parent's kind, its tag, classes, inline style and the attributes that
/// matter.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Kind {
    pub parent: Option<usize>,
    pub label: String,
}

/// How a document is built.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shape {
    /// The options and style sheets.
    pub frame: String,
    pub kinds: Vec<Kind>,
    /// Which child follows which in the elements of a kind: the kind, then the two.
    pub order: BTreeSet<(usize, i32, i32)>,
    /// The most of a kind one after another.
    pub runs: BTreeMap<usize, usize>,
    pub texts: BTreeMap<usize, Texts>,
    pub pages: usize,
    /// The kinds of elements that go over the end of a page.
    pub crossing: BTreeSet<usize>,
    /// The texts with a line that ends so close to the edge that Chromium may end it elsewhere, by
    /// their kind and a hash. In the samples it did not.
    pub close: BTreeSet<(usize, String)>,
    /// The kind of each element, in the order of the document.
    #[serde(skip)]
    pub of: Vec<Option<usize>>,
}

/// A file of what was proven.
#[derive(Clone, Debug, Deserialize)]
struct File {
    engine: String,
    shapes: Vec<Shape>,
}

/// The attributes that change nothing on paper.
fn is_silent(name: &str) -> bool {
    [
        "alt", "title", "href", "datetime", "for", "headers", "name", "role", "target", "rel",
        "cite",
    ]
    .contains(&name)
        || name.starts_with("aria-")
        || name.starts_with("on")
}

/// The width and height of an image in its own pixels.
fn image_size(url: &str) -> String {
    let Some(data) = image::bytes(url) else {
        return "unknown".to_owned();
    };
    let big = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let little = |at: usize, count: usize| {
        data.get(at..at + count).map(|bytes| {
            bytes
                .iter()
                .rev()
                .fold(0_u32, |sum, byte| sum << 8 | u32::from(*byte))
        })
    };
    let size = if data.starts_with(b"\x89PNG") {
        big(16).zip(big(20))
    } else if data.get(8..12) == Some(b"WEBP") {
        match data.get(12..16) {
            Some(b"VP8X") => little(24, 3)
                .zip(little(27, 3))
                .map(|(w, h)| (w + 1, h + 1)),
            Some(b"VP8 ") => little(26, 2)
                .zip(little(28, 2))
                .map(|(w, h)| (w & 0x3FFF, h & 0x3FFF)),
            _ => None,
        }
    } else {
        None
    };
    // One whose size is not read here is only itself.
    size.map_or_else(
        || hex(&Sha256::digest(&data)[..8]),
        |(width, height)| format!("{width}x{height}"),
    )
}

/// What a document says about its options and style sheets, as one line.
fn frame(document: &Document, options: &PageOptions) -> String {
    let mut sum = Sha256::new();
    for sheet in document.sheets() {
        sum.update((sheet.len() as u64).to_be_bytes());
        sum.update(sheet.as_bytes());
    }
    let margin = options.margin;
    format!(
        "{} {:?} background={} own-size={} margin={:?},{:?},{:?},{:?} css={}",
        document.doctype,
        options.format,
        options.print_background,
        options.prefer_css_page_size,
        margin.top,
        margin.right,
        margin.bottom,
        margin.left,
        hex(&sum.finalize()[..16])
    )
}

impl Shape {
    /// The shape of a document, but for what only the layout knows.
    pub fn of(document: &Document, options: &PageOptions) -> Self {
        let mut shape = Self {
            frame: frame(document, options),
            ..Self::default()
        };
        let asked = document.attributes_asked_for();
        let mut known: HashMap<Kind, usize> = HashMap::new();
        let mut of: Vec<Option<usize>> = Vec::with_capacity(document.elements.len());
        for element in &document.elements {
            let parent = element.parent.map(|parent| of[parent]);
            // Style sheets are in the frame, and a script or a title leaves no mark.
            if matches!(element.tag.as_str(), "style" | "script" | "title") || parent == Some(None)
            {
                of.push(None);
                continue;
            }
            let mut label = element.tag.clone();
            if let NodeData::Element { attrs, .. } = &element.node.data {
                let mut parts: Vec<String> = attrs
                    .borrow()
                    .iter()
                    .filter_map(|one| {
                        let name = one.name.local.to_string();
                        let value = &*one.value;
                        Some(match name.as_str() {
                            name if asked.contains(name) => format!("{name}={value}"),
                            "id" => "id".to_owned(),
                            "href" => "href".to_owned(),
                            "src" => format!("src={} {}", image::kind(value), image_size(value)),
                            name if is_silent(name) || name.starts_with("data-") => return None,
                            "class" => {
                                let mut classes: Vec<&str> = value
                                    .split_ascii_whitespace()
                                    .filter(|class| document.asks_for_class(class))
                                    .collect();
                                if classes.is_empty() {
                                    return None;
                                }
                                classes.sort_unstable();
                                format!("class={}", classes.join(" "))
                            }
                            // Only the room for the number matters: the check of the PDF reads it.
                            "start" => format!("start {}", value.trim().len()),
                            name => format!("{name}={value}"),
                        })
                    })
                    .collect();
                parts.sort();
                for part in parts {
                    label.push('|');
                    label.push_str(&part);
                }
            }
            let kind = Kind {
                parent: parent.flatten(),
                label,
            };
            let next = known.len();
            let number = *known.entry(kind.clone()).or_insert(next);
            if number == next {
                shape.kinds.push(kind);
            }
            of.push(Some(number));
        }
        shape.children(document, &of);
        shape.of = of;
        shape
    }

    /// The order of the children of each element, and its text.
    fn children(&mut self, document: &Document, of: &[Option<usize>]) {
        let numbers: HashMap<*const markup5ever_rcdom::Node, usize> = document
            .elements
            .iter()
            .enumerate()
            .map(|(index, element)| (std::rc::Rc::as_ptr(&element.node), index))
            .collect();
        for (index, element) in document.elements.iter().enumerate() {
            let Some(kind) = of[index] else { continue };
            let mut before = EDGE;
            let mut run = 0;
            for child in element.node.children.borrow().iter() {
                let next = match &child.data {
                    NodeData::Text { contents } => {
                        let contents = contents.borrow();
                        if contents.trim().is_empty() {
                            continue;
                        }
                        self.text(kind, &contents);
                        TEXT
                    }
                    NodeData::Element { .. } => {
                        match numbers
                            .get(&std::rc::Rc::as_ptr(child))
                            .and_then(|at| of[*at])
                        {
                            Some(kind) => kind as i32,
                            None => continue,
                        }
                    }
                    _ => continue,
                };
                self.order.insert((kind, before, next));
                run = if next == before { run + 1 } else { 1 };
                if next >= 0 {
                    let most = self.runs.entry(next as usize).or_default();
                    *most = run.max(*most);
                }
                before = next;
            }
            self.order.insert((kind, before, EDGE));
        }
    }

    fn text(&mut self, kind: usize, contents: &str) {
        let texts = self.texts.entry(kind).or_default();
        let words = contents.split(char::is_whitespace);
        texts.word = words
            .map(|word| word.chars().count())
            .max()
            .unwrap_or(0)
            .max(texts.word);
        texts.length = contents
            .split_whitespace()
            .map(|word| word.chars().count() + 1)
            .sum::<usize>()
            .max(texts.length);
        for character in contents.chars().filter(|c| !c.is_ascii()) {
            let script = text::script(character);
            if !texts.scripts.contains(&*script) {
                texts.scripts.insert(script.into_owned());
            }
        }
    }

    /// The tags down to a kind, which hold no words of the document.
    fn path(&self, kind: usize) -> String {
        let mut tags = Vec::new();
        let mut next = Some(kind);
        while let Some(at) = next {
            let tag = self.kinds[at].label.split('|').next().unwrap_or_default();
            let tag = tag.rsplit(':').next().unwrap_or_default();
            tags.push(if names::known(tag) { tag } else { "unknown" });
            next = self.kinds[at].parent;
        }
        tags.reverse();
        // The end says more than the start.
        let first = tags.len().saturating_sub(6);
        tags[first..].join(">")
    }
}

/// The part of a document that a template does not have, by how far the two agree.
struct Unknown {
    agree: usize,
    what: String,
}

impl Shape {
    /// Whether a document is built like this one, which stands for all samples of a template.
    /// Without `pages` only what is known before the layout is asked.
    fn holds(
        &self,
        other: &Self,
        index: &HashMap<(Option<usize>, &str), usize>,
    ) -> Result<(), Unknown> {
        if self.frame != other.frame {
            return Err(Unknown {
                agree: 0,
                what: "style sheet or options".to_owned(),
            });
        }
        // The kind here of each kind there.
        let mut same: Vec<usize> = Vec::with_capacity(other.kinds.len());
        for (at, kind) in other.kinds.iter().enumerate() {
            let parent = kind.parent.map(|parent| same[parent]);
            let Some(here) = index.get(&(parent, kind.label.as_str())) else {
                return Err(Unknown {
                    agree: 1 + at,
                    what: format!("element {}", other.path(at)),
                });
            };
            same.push(*here);
        }
        let all = other.kinds.len();
        let wrong = |step: usize, what: &str, kind: usize| Unknown {
            agree: all + step,
            what: format!("{what} {}", other.path(kind)),
        };
        let map = |child: i32| {
            if child < 0 {
                child
            } else {
                same[child as usize] as i32
            }
        };
        for (kind, before, after) in &other.order {
            if !self
                .order
                .contains(&(same[*kind], map(*before), map(*after)))
            {
                return Err(wrong(1, "order in", *kind));
            }
        }
        for (kind, run) in &other.runs {
            if self.runs.get(&same[*kind]).is_none_or(|most| run > most) {
                return Err(wrong(2, "number of", *kind));
            }
        }
        for (kind, texts) in &other.texts {
            let Some(known) = self.texts.get(&same[*kind]) else {
                return Err(wrong(3, "text in", *kind));
            };
            if let Some(script) = texts
                .scripts
                .iter()
                .find(|one| !known.scripts.contains(*one))
            {
                return Err(wrong(3, &format!("{script} in"), *kind));
            }
            if texts.word > known.word {
                return Err(wrong(3, "long word in", *kind));
            }
            if texts.length > known.length {
                return Err(wrong(3, "long text in", *kind));
            }
        }
        if other.pages > self.pages {
            return Err(Unknown {
                agree: all + 4,
                what: "pages".to_owned(),
            });
        }
        if let Some(kind) = other
            .crossing
            .iter()
            .find(|kind| !self.crossing.contains(&same[**kind]))
        {
            return Err(wrong(5, "page end in", *kind));
        }
        if let Some((kind, _)) = other
            .close
            .iter()
            .find(|(kind, text)| !self.close.contains(&(same[*kind], text.clone())))
        {
            return Err(wrong(6, "line end in", *kind));
        }
        Ok(())
    }
}

/// The templates that are proven.
#[derive(Debug, Default)]
pub struct Templates {
    shapes: Vec<Shape>,
}

impl Templates {
    /// Those of this crate: its Markdown templates.
    pub fn own() -> std::io::Result<Self> {
        let mut templates = Self::default();
        templates.add(include_str!("../templates/proven.json"))?;
        Ok(templates)
    }

    /// Adds every file of a folder; one that is not there has none.
    pub fn open(&mut self, folder: &Path) -> std::io::Result<()> {
        let files = match std::fs::read_dir(folder) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        let mut files: Vec<_> = files
            .map(|file| file.map(|file| file.path()))
            .collect::<Result<_, _>>()?;
        files.sort();
        for file in files {
            if file.extension().is_some_and(|end| end == "json") {
                self.add(&std::fs::read_to_string(&file)?)
                    .map_err(|error| {
                        std::io::Error::other(format!("{}: {error}", file.display()))
                    })?;
            }
        }
        Ok(())
    }

    fn add(&mut self, file: &str) -> std::io::Result<()> {
        let file: File = serde_json::from_str(file)?;
        // A proof is of the engine and the fonts it was made with.
        if file.engine == engine() {
            self.shapes.extend(file.shapes);
        } else {
            eprintln!(
                "pdf-maker: a template file of {:?} is left out: this is {:?}",
                file.engine,
                engine()
            );
        }
        Ok(())
    }

    /// Why no template holds a document.
    pub fn refuses(&self, shape: &Shape) -> Option<Note> {
        let mut closest: Option<Unknown> = None;
        for one in &self.shapes {
            let index: HashMap<(Option<usize>, &str), usize> = one
                .kinds
                .iter()
                .enumerate()
                .map(|(at, kind)| ((kind.parent, kind.label.as_str()), at))
                .collect();
            match one.holds(shape, &index) {
                Ok(()) => return None,
                Err(unknown) => {
                    if closest
                        .as_ref()
                        .is_none_or(|other| unknown.agree > other.agree)
                    {
                        closest = Some(unknown);
                    }
                }
            }
        }
        let what = closest.map_or_else(|| "no template".to_owned(), |unknown| unknown.what);
        Some(Note::new("template_not_proven", &what))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::document::Document;

    fn shape(html: &str) -> Shape {
        let mut shape = Shape::of(&Document::read(html), &PageOptions::default());
        shape.pages = 1;
        shape
    }

    fn refusal(sample: &str, html: &str) -> Option<String> {
        let templates = Templates {
            shapes: vec![shape(sample)],
        };
        templates.refuses(&shape(html)).map(|note| note.detail)
    }

    const SAMPLE: &str = "<!doctype html><style>p{color:red}.a{top:0}</style><p class='a b'>Total 1,200.00 for Zoë</p><ul><li>One<li>Two<li>Three</ul><hr>";

    #[test]
    fn the_proof_of_the_markdown_templates_is_of_this_renderer() {
        let file: File = serde_json::from_str(include_str!("../templates/proven.json")).unwrap();
        assert_eq!(file.engine, engine(), "renew it with fidelity/prove.py");
        assert!(file.shapes.len() >= 3);
    }

    #[test]
    fn other_words_are_the_same_template() {
        for html in [
            SAMPLE,
            "<!doctype html><style>p{color:red}.a{top:0}</style><p class='c a' data-x=1>Fee 7</p><ul><li>One</ul><hr>",
        ] {
            assert_eq!(refusal(SAMPLE, html), None, "{html}");
        }
    }

    #[test]
    fn says_the_first_part_that_is_unknown() {
        let html = |from: &str, to: &str| SAMPLE.replacen(from, to, 1);
        for (html, what) in [
            (html("red", "blue"), "style sheet or options"),
            (
                html("<p class", "<p style='color:blue' class"),
                "element html>body>p",
            ),
            (html("a b", "b"), "element html>body>p"),
            (
                html("<hr>", "<janedoe>x</janedoe>"),
                "element html>body>unknown",
            ),
            (html("1,200.00", "1,200,000.00"), "long word in html>body>p"),
            (html("Zoë", "Zoë and Ada"), "long text in html>body>p"),
            (html("Zoë", "Łó"), "text latin extended in html>body>p"),
            (html("<li>One", "<li>One<li>1"), "number of html>body>ul>li"),
            (html("<hr>", "<hr><hr>"), "order in html>body"),
            (html("<hr>", "<hr>Paid"), "order in html>body"),
        ] {
            assert_eq!(refusal(SAMPLE, &html).as_deref(), Some(what), "{html}");
        }
    }
}
