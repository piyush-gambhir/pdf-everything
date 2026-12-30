//! Renders one document with the engine, with the pages, margins and fonts it would have in
//! Chromium, and says where the result would differ.
//!
//! This is a plain library: a [`Renderer`] takes HTML or Markdown and typed options, and gives a
//! PDF with notes, or a [`Failure`]. It knows nothing of HTTP, Lambda or processes. Those are the
//! crate's feature `service`; without it only this module, `markdown` and `options` are built.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub mod css;
pub mod document;
pub mod expect;
pub mod fonts;
mod image;
mod names;
mod paper;
pub mod proof;
pub mod survey;
pub mod template;
pub mod text;

use crate::markdown;
use crate::options::{MarkdownOptions, PageOptions};
use fonts::{Choice, Fonts};
use survey::Survey;
use template::{Shape, Templates};

/// Something to know about a result: a code, and the name of the CSS property or the number of
/// things it is about. Never text of the document.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Note {
    pub code: Cow<'static, str>,
    pub detail: String,
}

impl Note {
    pub fn new(code: &'static str, detail: &str) -> Self {
        Self {
            code: code.into(),
            detail: detail.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RenderLimits {
    pub max_pages: usize,
    pub max_output_bytes: usize,
    pub time: Duration,
    pub memory: u64,
}

#[derive(Debug)]
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: usize,
    /// What is missing from the PDF, and from one by Chromium too.
    pub warnings: Vec<Note>,
    /// How the document is built.
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Failure {
    TooManyPages,
    TooLarge {
        bytes: usize,
    },
    OutOfTime,
    OutOfMemory,
    /// The engine would show this document differently.
    NeedsBrowser(Vec<Note>),
    Other(String),
}

/// The page rule that comes before the document's own styles, as Chromium's defaults do: the paper
/// and margins of the request, and the default font. `<b>` is bolder than the text around it, which the engine only does in text
/// that is not bold. Headless Chromium shows no scroll bars. An
/// important declaration in the first layer wins over every other one.
fn page_rule(options: &PageOptions) -> String {
    let (width, height) = options.format.paper();
    let margin = options.margin;
    let side = |side: Option<f32>| side.unwrap_or(0.0);
    format!(
        "@page{{size:{width}pt {height}pt;margin:{}pt {}pt {}pt {}pt}}:where(html){{font-family:sans-serif}}:where(b,strong){{font-weight:bolder}}@layer pdf-maker{{*{{scrollbar-width:none!important}}}}",
        side(margin.top),
        side(margin.right),
        side(margin.bottom),
        side(margin.left)
    )
}

/// Added to the style sheet for more layouts, which show whether a line ends close to the edge.
///
/// The engine draws text in an embedded font with weights to choose from a little narrower than
/// Chromium, by up to 0.0006 of its size a letter, and never wider. A line that Chromium would end a
/// word earlier ends there with the first of these too, whose spaces have that much for seven
/// letters. In other fonts the two differ by a quarter of that, to either side. The columns of a table
/// share what is left, so that one of them can be half a pixel narrower than in Chromium: that is the
/// second. It has narrower spaces everywhere else too: where bold and other text share a line, the
/// rounding of each part lets one more word fit in Chromium.
fn other_spaces(embedded: bool) -> [&'static str; 2] {
    if embedded {
        [
            ":where(*){word-spacing:.004em}",
            ":where(*){word-spacing:-.001em}:where(td,th,td *,th *){word-spacing:-.004em}:where(td,th){text-indent:-.5px}",
        ]
    } else {
        [
            ":where(*){word-spacing:.002em}",
            ":where(*){word-spacing:-.002em}:where(td,th){text-indent:-.1px}",
        ]
    }
}

/// Messages of the engine about a document that was accepted. Every one is a reason to use a
/// browser but the images that are on the network, which Chromium does not load either.
fn objections(diagnostics: &[fagus::Diagnostic]) -> BTreeSet<Note> {
    diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.code != "resource.not-loaded"
                || !(diagnostic.message.contains("`http://")
                    || diagnostic.message.contains("`https://"))
        })
        .map(|diagnostic| Note {
            code: diagnostic.code.replace(['.', '-'], "_").into(),
            detail: String::new(),
        })
        .collect()
}

/// The engine leaves the root out; with it, the elements are those of the document.
fn with_root(layout: Option<fagus::Layout>, nodes: &[expect::Node]) -> fagus::Layout {
    let mut layout = layout.unwrap_or_default();
    let mut root = fagus::LayoutElement::default();
    root.id = nodes
        .first()
        .map(|node| node.id.clone())
        .unwrap_or_default();
    layout.elements.insert(0, root);
    layout
}

/// Renders documents. For those of different customers, use a new renderer in a new process each:
/// the engine finds the embedded fonts it has read by a hash of 64 bits, for as long as it runs,
/// and two fonts can be made to have the same (fagus 1.5.1).
pub struct Renderer {
    fonts: Fonts,
    /// The engine that is ready, and the fonts it has.
    engine: (Choice, fagus::Engine),
    /// The creation date of every PDF, instead of the time.
    created: Option<fagus::Date>,
    gate: Gate,
    templates: Templates,
}

/// What a document must have for the engine to draw it. The check of the finished PDF comes after
/// each of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Gate {
    /// It is built like one of the proven templates, and all that is in it is in `accepted.txt`.
    #[default]
    Templates,
    /// All that is in it is in `accepted.txt`. That says little about all of it together.
    Features,
    /// The same, to prove a template with.
    Shapes,
    /// Nothing, to find out what can be accepted.
    Unchecked,
}

impl Renderer {
    pub fn new(fonts: &Path, created: Option<u64>) -> std::io::Result<Self> {
        let fonts = Fonts::open(fonts)?;
        let choice = Choice::default();
        let renderer = Self {
            engine: (choice, fonts.engine(choice)?),
            fonts,
            created: created.map(fagus::Date::from_unix),
            gate: Gate::default(),
            templates: Templates::own()?,
        };
        // The first document of an engine parses its own style sheet and shapes its first text.
        let _ = renderer
            .engine
            .1
            .render(&fagus::Document::html("<!doctype html><p><b>1</b> A"));
        Ok(renderer)
    }

    /// Adds the template files of a folder to those of this crate.
    pub fn templates(mut self, folder: &Path) -> std::io::Result<Self> {
        self.templates.open(folder)?;
        Ok(self)
    }

    /// A renderer that draws every document whose features are accepted one by one, also when
    /// nobody has compared them together. Some of its PDFs will differ from Chromium's: a line that
    /// ends close to the edge is not refused either.
    #[must_use]
    pub fn accepting_unproven_templates(mut self) -> Self {
        self.gate = Gate::Features;
        self
    }

    /// A renderer that `fidelity/prove.py` makes template files with.
    #[must_use]
    pub fn proving(mut self) -> Self {
        self.gate = Gate::Shapes;
        self
    }

    /// A renderer that does not ask whether what a document holds is accepted. It is how
    /// `accepted.txt` comes about, and nothing else must use it.
    #[must_use]
    pub fn trying(mut self) -> Self {
        self.gate = Gate::Unchecked;
        self
    }

    fn engine(&mut self, choice: Choice) -> std::io::Result<&fagus::Engine> {
        if self.engine.0 != choice {
            // The old one goes first: both would hold their fonts in memory.
            self.engine.1 = fagus::Engine::new();
            self.engine = (choice, self.fonts.engine(choice)?);
        }
        Ok(&self.engine.1)
    }

    fn run(
        &mut self,
        html: &str,
        choice: Choice,
        limits: RenderLimits,
    ) -> Result<fagus::Output, Failure> {
        let created = self.created;
        let engine = self
            .engine(choice)
            .map_err(|error| Failure::Other(error.to_string()))?;
        let mut document = fagus::Document::html(html).report_layout(true).limits(
            fagus::Limits::new()
                .memory(Some(limits.memory))
                .time(Some(limits.time)),
        );
        if let Some(created) = created {
            document = document.created(created);
        }
        engine.render(&document).map_err(|error| match error {
            fagus::Error::MemoryBudget { .. } => Failure::OutOfMemory,
            fagus::Error::TimeLimit { .. } => Failure::OutOfTime,
            // The text of other errors may quote the document.
            _ => Failure::Other("The document could not be rendered.".to_owned()),
        })
    }

    /// Renders Markdown in one of the templates.
    pub fn render_markdown(
        &mut self,
        markdown: &str,
        options: &MarkdownOptions,
        limits: RenderLimits,
    ) -> Result<Rendered, Failure> {
        let html = markdown::page(markdown, options.template, options.title.as_deref()).map_err(
            |what| Failure::NeedsBrowser(vec![Note::new("markdown_not_verified", what)]),
        )?;
        self.render(&html, &options.page, limits)
    }

    /// Where the layout is one that the engine is known to get wrong.
    ///
    /// The items of a flex or grid container are on more than one page: Chromium then often ends the
    /// page at another place, and what follows is elsewhere on every page after it. An underlined
    /// part goes on in the next line: the engine underlines the space at the end of the line too.
    fn cut(survey: &Survey, layout: &fagus::Layout) -> Option<Note> {
        let pages: HashMap<&str, &[fagus::LayoutBox]> = layout
            .elements
            .iter()
            .map(|element| (element.id.as_str(), &*element.boxes))
            .collect();
        let broken = |id: &String| pages.get(id.as_str()).is_some_and(|boxes| boxes.len() > 1);
        if survey.underlined.iter().any(broken) {
            return Some(Note::new("cut_by_line", "underline"));
        }
        let apart = survey.beside.iter().any(|items| {
            let mut pages = items
                .iter()
                .filter_map(|id| pages.get(id.as_str()))
                .flat_map(|boxes| boxes.iter().map(|one| one.page));
            pages
                .next()
                .is_some_and(|first| pages.any(|page| page != first))
        });
        apart.then(|| Note::new("cut_by_page", "flex or grid"))
    }

    /// Adds to the shape of a document what the layout says: its pages, and what goes over the end
    /// of one. Says whether a table or a column does.
    fn paged(survey: &mut Survey, layout: &fagus::Layout) -> bool {
        survey.shape.pages = layout.pages.len();
        let mut found = false;
        for (at, element) in layout.elements.iter().enumerate() {
            let mut pages = element.boxes.iter().map(|one| one.page);
            let first = pages.next();
            if pages.any(|page| Some(page) != first) {
                found |= survey.breakable.contains(&at);
                if let Some(Some(kind)) = survey.shape.of.get(at) {
                    survey.shape.crossing.insert(*kind);
                }
            }
        }
        found
    }

    pub fn render(
        &mut self,
        html: &str,
        options: &PageOptions,
        limits: RenderLimits,
    ) -> Result<Rendered, Failure> {
        let (width, height) = options.format.paper();
        let sum = |a: Option<f32>, b: Option<f32>| a.unwrap_or(0.0) + b.unwrap_or(0.0);
        if sum(options.margin.left, options.margin.right) >= width
            || sum(options.margin.top, options.margin.bottom) >= height
        {
            return Err(Failure::Other(
                "The margins leave no room on the page.".to_owned(),
            ));
        }

        // A browser stops waiting for the document then. Here nothing is loaded, so the time counts
        // for the layout.
        let limits = RenderLimits {
            time: limits.time.min(options.navigation_timeout),
            ..limits
        };
        let (mut survey, document) = Survey::of(html, options);
        let mut reasons = survey.refusals();
        if self.gate == Gate::Unchecked {
            reasons.retain(|reason| reason.code != "not_verified");
        }
        // Said alone: what a document holds matters less than that nobody has seen its like.
        if self.gate == Gate::Templates
            && let Some(unknown) = self.templates.refuses(&survey.shape)
        {
            return Err(Failure::NeedsBrowser(vec![unknown]));
        }
        if !reasons.is_empty() {
            return Err(Failure::NeedsBrowser(reasons.into_iter().collect()));
        }
        let rule = page_rule(options);
        let prepared = document
            .write(&rule)
            .map_err(|error| Failure::Other(error.to_string()))?;
        let choice = Choice::of(&survey);
        let output = self.run(&prepared, choice, limits)?;
        // It stopped in the middle of the document, however many pages are allowed.
        if output
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "layout.too-many-pages")
        {
            return Err(Failure::TooManyPages);
        }
        reasons.extend(objections(&output.diagnostics));
        let layout = with_root(output.layout, &survey.nodes);
        reasons.extend(Self::cut(&survey, &layout));
        let is_cut = Self::paged(&mut survey, &layout);
        match self.gate {
            // Asked again with what the layout says.
            Gate::Templates => reasons.extend(self.templates.refuses(&survey.shape)),
            // No list of features says where a table or a column is cut.
            Gate::Features if is_cut => {
                reasons.insert(Note::new("cut_by_page", "table or columns"));
            }
            Gate::Features | Gate::Unchecked | Gate::Shapes => {}
        }

        let paper = (width, height);
        let own_size = survey.page_size.filter(|_| options.prefer_css_page_size);
        let mut pdf = output.pdf;
        if reasons.is_empty() {
            // Before the pages are put on other paper: the layout says where things are on these.
            let seen = proof::read(pdf.clone());
            let tell = matches!(self.gate, Gate::Unchecked | Gate::Shapes);
            let wrong = match &seen {
                None => Some("file"),
                Some(seen) => proof::differs(
                    seen,
                    &survey.nodes,
                    &layout,
                    &|page, pages| survey.margins.on(page, pages),
                    tell,
                ),
            };
            reasons.extend(wrong.map(|what| Note::new("proof_failed", what)));
            if reasons.is_empty()
                && seen.as_ref().is_some_and(|seen| {
                    seen.leaves_a_line_alone(&survey.nodes, &layout, &survey.blocks)
                })
            {
                reasons.insert(Note::new("cut_by_page", "single line"));
            }
            if reasons.is_empty()
                && matches!(self.gate, Gate::Templates | Gate::Shapes)
                && let Some(seen) = &seen
            {
                let embedded = survey.keys.contains("font-face font-family");
                for spaces in other_spaces(embedded) {
                    let html = prepared.replacen(&rule, &format!("{spaces}{rule}"), 1);
                    let output = self.run(&html, choice, limits)?;
                    let other = with_root(output.layout, &survey.nodes);
                    let close = proof::read(output.pdf).and_then(|read| {
                        seen.other_lines(&layout, (&read, &other), &survey.nodes, &survey.blocks)
                    });
                    let Some(close) = close else {
                        reasons.insert(Note::new("proof_failed", "line ends"));
                        break;
                    };
                    let of = &survey.shape.of;
                    survey.shape.close.extend(
                        close
                            .into_iter()
                            .filter_map(|(block, text)| Some((of[block]?, text))),
                    );
                }
                if self.gate == Gate::Templates && !survey.shape.close.is_empty() {
                    reasons.extend(self.templates.refuses(&survey.shape));
                }
            }
            let own = own_size.or(survey.page_size).unwrap_or(paper);
            let size = seen
                .iter()
                .flat_map(|seen| &seen.sizes)
                .find(|page| (own.0 - page.0).abs() >= 1.5 || (own.1 - page.1).abs() >= 1.5);
            reasons.extend(size.map(|(width, height)| {
                Note::new("proof_failed", &format!("page size {width:.0}x{height:.0}"))
            }));
        }
        if let Some(own) = survey.page_size
            && own_size.is_none()
        {
            pdf = paper::put_on(pdf, own, paper).map_err(|_| {
                Failure::Other("The pages could not be put on the paper.".to_owned())
            })?;
        }
        // Said before the limits: the engine's pages mean nothing where its layout is wrong.
        if !reasons.is_empty() {
            return Err(Failure::NeedsBrowser(reasons.into_iter().collect()));
        }
        if output.pages > limits.max_pages {
            return Err(Failure::TooManyPages);
        }
        if pdf.len() > limits.max_output_bytes {
            return Err(Failure::TooLarge { bytes: pdf.len() });
        }
        let warnings = [
            ("resource_not_loaded", survey.missing_images),
            ("script_not_run", survey.scripts),
        ]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(code, count)| Note::new(code, &count.to_string()))
        .collect();
        Ok(Rendered {
            pdf,
            pages: output.pages,
            warnings,
            shape: survey.shape,
        })
    }
}
