//! Merge, split, extract, reorder and remove. Pages that are left out leave the file with all that
//! belongs to them; links and form fields of the others keep working.
//!
//! A [`Plan`] says what stays for a choice of pages: which objects are gone, and which are changed
//! so that they do not lead to anything of the other pages. Split, extract and merge copy what
//! stays into a new file. Remove and reorder change the file as it is.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::error::{Error, Result};
use crate::forms;
use crate::leftovers;
use crate::links;
use crate::options::PageRange;
use crate::pdf::{self, Pdf, lookup};
use crate::used::{self, Cache, Names, Unknown};

const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// Limits on a split, far above what people ask for: a short request can ask for a great deal.
const MOST_PARTS: usize = 20_000;
const MOST_PAGES_OF_PARTS: usize = 1_000_000;

pub fn merge(files: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    if files.is_empty() {
        return Err(Error::EmptyInput(
            "At least one input PDF is required".to_owned(),
        ));
    }
    let mut output = Output::new();
    let is_merged = files.len() > 1;
    for file in files {
        let mut source = Source::new(&file)?;
        drop(file);
        links::settle(&mut source.pdf, &HashSet::new(), is_merged)?;
        let all: Vec<usize> = (0..source.pdf.pages.len()).collect();
        output.append(&mut source, &all, true)?;
    }
    output.finish(u64::MAX)
}

/// One file for each range, or for each page. Together they may have `largest` bytes.
pub fn split(file: &[u8], ranges: Option<&[PageRange]>, largest: u64) -> Result<Vec<Vec<u8>>> {
    let mut source = Source::new(file)?;
    links::settle(&mut source.pdf, &HashSet::new(), false)?;
    let total = source.pdf.pages.len();
    let too_much = || {
        Err(Error::bad(format!(
            "A split makes at most {MOST_PARTS} files with {MOST_PAGES_OF_PARTS} pages together."
        )))
    };
    if ranges.map_or(total, <[PageRange]>::len) > MOST_PARTS {
        return too_much();
    }
    let mut parts: Vec<Vec<usize>> = Vec::new();
    match ranges {
        None => parts.extend((0..total).map(|page| vec![page])),
        Some(ranges) => {
            let mut together = 0;
            for range in ranges {
                let pages = range.in_order(total);
                together += pages.len();
                if together > MOST_PAGES_OF_PARTS {
                    return too_much();
                }
                parts.push(pages);
            }
        }
    }
    let mut files = Vec::new();
    let mut left = largest;
    for pages in parts.iter().filter(|pages| !pages.is_empty()) {
        let mut output = Output::new();
        output.append(&mut source, pages, false)?;
        let file = output.finish(left)?;
        left -= file.len() as u64;
        files.push(file);
    }
    Ok(files)
}

pub fn extract(file: &[u8], range: &PageRange) -> Result<Vec<u8>> {
    let mut source = Source::new(file)?;
    let pages = range.as_written(source.pdf.pages.len());
    if pages.is_empty() {
        return Err(Error::EmptyInput("No valid pages selected".to_owned()));
    }
    links::settle(&mut source.pdf, &HashSet::new(), false)?;
    let mut output = Output::new();
    output.append(&mut source, &pages, true)?;
    output.finish(u64::MAX)
}

pub fn reorder(file: &[u8], order: &[u64]) -> Result<Vec<u8>> {
    let source = Source::new(file)?;
    let total = source.pdf.pages.len();
    if order.len() != total {
        return Err(Error::bad(format!(
            "Order array length ({}) must equal total page count ({total})",
            order.len()
        )));
    }
    if let Some(page) = order.iter().find(|page| **page > total as u64) {
        return Err(Error::PageOutOfRange {
            page: *page,
            pages: total,
        });
    }
    let pages: Vec<usize> = order.iter().map(|page| *page as usize - 1).collect();
    if pages.iter().collect::<HashSet<_>>().len() != total {
        return Err(Error::bad(
            "Order must be a permutation of 1..N covering every page exactly once",
        ));
    }
    source.rearrange(&pages)
}

pub fn remove(file: &[u8], range: &PageRange) -> Result<Vec<u8>> {
    let source = Source::new(file)?;
    let total = source.pdf.pages.len();
    let removed: HashSet<usize> = range.as_written(total).into_iter().collect();
    if removed.len() >= total {
        return Err(Error::EmptyInput(
            "Cannot remove all pages — at least one page must remain".to_owned(),
        ));
    }
    let kept: Vec<usize> = (0..total).filter(|page| !removed.contains(page)).collect();
    source.rearrange(&kept)
}

fn tree(kids: Vec<Object>) -> Object {
    let mut root = Dictionary::new();
    root.set("Type", "Pages");
    root.set("Count", kids.len() as i64);
    root.set("Kids", kids);
    root.into()
}

/// Which part of a file an object belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// The document as a whole: its catalog, the tree of pages, the structure.
    Whole,
    Page,
    /// A page that is not in the tree. An older program left it behind.
    LostPage,
    /// An annotation or a part of the form.
    Part,
}

/// A file that pages are taken from.
struct Source {
    pdf: Pdf,
    owners: HashMap<ObjectId, Owner>,
    annotations: HashMap<ObjectId, Vec<ObjectId>>,
    /// The group or field that a part of the form is in, `None` at the top, and its place there.
    form: HashMap<ObjectId, (Option<ObjectId>, usize)>,
    /// Fields that show nowhere.
    unplaced: Vec<ObjectId>,
    /// Widgets that no page lists, by the page they say they are on.
    strays: HashMap<ObjectId, Vec<ObjectId>>,
    /// Objects cut down to what they use, once for all parts of a split.
    trimmed: HashMap<ObjectId, std::result::Result<Option<Rc<Object>>, Unknown>>,
    cache: Cache,
    /// The buttons of the fields that lost some, by the field.
    buttons: HashMap<ObjectId, Rc<Buttons>>,
}

/// What the buttons of one field stand for.
struct Buttons {
    /// The state of each when it is on.
    states: Vec<Option<Vec<u8>>>,
    /// Those that are on by the value of the field. `None` when it has no value, or one that none
    /// of them stands for.
    lit: Option<Vec<usize>>,
    default: Option<Vec<u8>>,
}

/// What stays of a file for a choice of pages.
struct Plan {
    /// Whether any page is left out.
    omits: bool,
    pages: HashSet<ObjectId>,
    parts: HashSet<ObjectId>,
    /// Objects that differ from those of the source.
    changed: HashMap<ObjectId, Rc<Object>>,
    /// What the pages lead to.
    reached: HashSet<ObjectId>,
}

impl Source {
    fn new(file: &[u8]) -> Result<Self> {
        let mut pdf = Pdf::load(file)?;
        pdf.number_annotations();
        pdf.number_shared_resources();
        let pages: HashSet<ObjectId> = pdf.pages.iter().copied().collect();
        let annotations: HashMap<ObjectId, Vec<ObjectId>> = pages
            .iter()
            .map(|page| (*page, pdf.annotations(*page)))
            .collect();
        let mut owners = HashMap::new();
        for (id, object) in &pdf.doc.objects {
            let Ok(dict) = object.as_dict() else { continue };
            let owner = match lookup(&pdf.doc, dict, b"Type").as_name() {
                Ok(b"Pages" | b"Catalog" | b"StructTreeRoot") => Owner::Whole,
                Ok(b"Page") => Owner::LostPage,
                _ if is_name(lookup(&pdf.doc, dict, b"Subtype"), b"Widget") => Owner::Part,
                _ => continue,
            };
            owners.insert(*id, owner);
        }
        owners.extend(annotations.values().flatten().map(|id| (*id, Owner::Part)));

        let mut form = HashMap::new();
        let mut unplaced = Vec::new();
        let inside = |list: &Object, parent: Option<ObjectId>| -> Vec<_> {
            list.as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter_map(|(place, item)| Some((item.as_reference().ok()?, (parent, place))))
                .collect()
        };
        let mut open: Vec<(ObjectId, (Option<ObjectId>, usize))> = pdf
            .form()
            .map(|form| inside(lookup(&pdf.doc, form, b"Fields"), None))
            .unwrap_or_default();
        while let Some((id, place)) = open.pop() {
            let Some(dict) = pdf.dict(id) else { continue };
            if form.contains_key(&id) {
                continue;
            }
            form.insert(id, place);
            let kids = lookup(&pdf.doc, dict, b"Kids");
            open.extend(inside(kids, Some(id)));
            if kids.is_null() && !owners.contains_key(&id) {
                unplaced.push(id);
            }
            owners.insert(id, Owner::Part);
        }
        owners.extend(pages.iter().map(|id| (*id, Owner::Page)));
        let listed: HashSet<ObjectId> = annotations.values().flatten().copied().collect();
        let mut strays: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
        for (id, _) in owners
            .iter()
            .filter(|(id, owner)| **owner == Owner::Part && !listed.contains(id))
        {
            let page = pdf.dict(*id).and_then(|dict| dict.get(b"P").ok());
            if let Some(page) = page.and_then(|page| page.as_reference().ok()) {
                strays.entry(page).or_default().push(*id);
            }
        }
        Ok(Self {
            pdf,
            owners,
            annotations,
            form,
            unplaced,
            strays,
            trimmed: HashMap::new(),
            cache: Cache::default(),
            buttons: HashMap::new(),
        })
    }

    /// `unplaced` keeps fields that show nowhere, which a file can compute with.
    fn plan(&mut self, pages: &[usize], unplaced: bool) -> Result<Plan> {
        let chosen: HashSet<ObjectId> = pages.iter().map(|page| self.pdf.pages[*page]).collect();
        let omits = chosen.len() < self.annotations.len();
        let mut parts: HashSet<ObjectId> = chosen
            .iter()
            .flat_map(|page| self.annotations[page].iter().copied())
            .collect();
        parts.extend(
            chosen
                .iter()
                .filter_map(|page| self.strays.get(page))
                .flatten(),
        );
        if unplaced {
            parts.extend(&self.unplaced);
        }
        if !omits {
            let all = self
                .owners
                .iter()
                .filter(|(_, owner)| **owner == Owner::Part);
            parts.extend(all.map(|(part, _)| *part));
        }
        // The groups that a part of the form is in.
        for part in parts.clone() {
            let mut at = self.form.get(&part).and_then(|(parent, _)| *parent);
            while let Some(id) = at {
                if !parts.insert(id) {
                    break;
                }
                at = self.form.get(&id).and_then(|(parent, _)| *parent);
            }
        }
        let mut plan = Plan {
            omits,
            pages: chosen,
            parts,
            changed: HashMap::new(),
            reached: HashSet::new(),
        };
        let mut inside: HashMap<ObjectId, Vec<(usize, ObjectId)>> = HashMap::new();
        for part in &plan.parts {
            if let Some((Some(parent), place)) = self.form.get(part) {
                inside.entry(*parent).or_default().push((*place, *part));
            }
        }
        for (group, mut kids) in inside {
            kids.sort_unstable();
            self.drop_lost_kids(&mut plan, group, &kids)?;
        }
        let open: Vec<ObjectId> = plan.pages.iter().copied().collect();
        for page in &open {
            let mut page_object = settled(&self.pdf, *page);
            if omits {
                self.trim_page(*page, &mut page_object)?;
                // Data that programs keep for themselves, and stories that go on on other pages.
                page_object.remove(b"PieceInfo");
                page_object.remove(b"B");
            }
            plan.changed.insert(*page, Rc::new(page_object.into()));
        }
        self.follow(&mut plan, open)?;
        Ok(plan)
    }

    /// Adds what these objects lead to, without what the drawings on the way do not use.
    fn follow(&mut self, plan: &mut Plan, mut open: Vec<ObjectId>) -> Result<()> {
        while let Some(id) = open.pop() {
            if plan.is_gone(self, id) || !plan.reached.insert(id) {
                continue;
            }
            if plan.omits
                && !plan.changed.contains_key(&id)
                && let Some(trimmed) = self.trim(id)?
            {
                plan.changed.insert(id, trimmed);
            }
            let object = plan
                .changed
                .get(&id)
                .map(Rc::as_ref)
                .or_else(|| self.pdf.doc.objects.get(&id));
            if let Some(object) = object {
                pdf::references(object, &mut |id| open.push(id));
            }
        }
        Ok(())
    }

    /// Takes the resources out of a page that it does not use.
    fn trim_page(&mut self, id: ObjectId, page: &mut Dictionary) -> Result<()> {
        let doc = &self.pdf.doc;
        let Ok(resources) = lookup(doc, page, b"Resources").as_dict() else {
            return Ok(());
        };
        let mut read = || {
            let mut names = Names::default();
            names.read(&used::page_content(doc, page)?)?;
            for annotation in &self.annotations[&id] {
                for look in looks_without_resources(&self.pdf, *annotation) {
                    names.read(&pdf::unpack(doc, look).ok_or(Unknown)?)?;
                }
            }
            used::trim_resources(doc, resources, names, &mut self.cache)
        };
        let trimmed = match read() {
            Ok(trimmed) => trimmed,
            Err(Unknown) if has_names(doc, resources) => return Err(uncertain()),
            Err(Unknown) => return Ok(()),
        };
        page.set("Resources", trimmed);
        Ok(())
    }

    fn trim(&mut self, id: ObjectId) -> Result<Option<Rc<Object>>> {
        let Some(object) = self.pdf.doc.objects.get(&id) else {
            return Ok(None);
        };
        let doc = &self.pdf.doc;
        let cache = &mut self.cache;
        let trimmed = self.trimmed.entry(id).or_insert_with(|| {
            let trimmed = used::trim(doc, object, cache)?;
            // Programs keep data of their own here, at times the whole document they work on.
            let holds_private = private_dict(object).is_some_and(|dict| dict.has(b"PieceInfo"));
            let changed = trimmed.is_some() || holds_private;
            Ok(changed.then(|| {
                let mut object = trimmed.unwrap_or_else(|| object.clone());
                if let Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) = &mut object
                {
                    dict.remove(b"PieceInfo");
                }
                Rc::new(object)
            }))
        });
        match trimmed {
            Ok(trimmed) => Ok(trimmed.clone()),
            // Without names in its list it cannot give anything of other pages away.
            Err(Unknown)
                if private_dict(object)
                    .and_then(|dict| lookup(doc, dict, b"Resources").as_dict().ok())
                    .is_some_and(|resources| has_names(doc, resources)) =>
            {
                Err(uncertain())
            }
            Err(Unknown) => Ok(None),
        }
    }

    /// Takes the kids out of a group or a field that are not among `kids`, which are in their order
    /// with their places. What the field says about its buttons goes with them.
    fn drop_lost_kids(
        &mut self,
        plan: &mut Plan,
        id: ObjectId,
        kids: &[(usize, ObjectId)],
    ) -> Result<()> {
        let pdf = &self.pdf;
        let Some(dict) = pdf.dict(id) else {
            return Ok(());
        };
        let Ok(all) = lookup(&pdf.doc, dict, b"Kids").as_array() else {
            return Ok(());
        };
        if all.len() == kids.len() {
            return Ok(());
        }
        // Without the long list, which is not worth a copy.
        let mut changed: Dictionary = dict
            .iter()
            .filter(|(key, _)| !matches!(&key[..], b"Kids" | b"PieceInfo"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let staying: Vec<Object> = kids.iter().map(|(_, id)| Object::Reference(*id)).collect();
        changed.set("Kids", staying);
        let is_button = pdf
            .inherited(id, b"FT")
            .is_some_and(|kind| is_name(pdf.resolve(kind), b"Btn"))
            && !kids
                .iter()
                .any(|(_, kid)| pdf.entry(*kid, b"T").as_str().is_ok());
        if is_button {
            // The names of the choices are in the order of the buttons.
            if let Ok(names) = lookup(&pdf.doc, dict, b"Opt").as_array()
                && names.len() == all.len()
            {
                let names: Vec<Object> = kids
                    .iter()
                    .map(|(place, _)| names[*place].clone())
                    .collect();
                changed.set("Opt", names);
            }
            let buttons = if let Some(known) = self.buttons.get(&id) {
                Rc::clone(known)
            } else {
                let known = Rc::new(Buttons::read(pdf, id, all)?);
                self.buttons.insert(id, Rc::clone(&known));
                known
            };
            let stays = |state: &[u8]| {
                kids.iter()
                    .any(|(place, _)| buttons.states[*place].as_deref() == Some(state))
            };
            if let Some(default) = &buttons.default
                && buttons.states.contains(&Some(default.clone()))
                && !stays(default)
            {
                changed.remove(b"DV");
            }
            if let Some(lit) = &buttons.lit {
                if !kids.iter().any(|(place, _)| lit.contains(place)) {
                    // Also where a group above has the value.
                    changed.set("V", Object::Name(b"Off".to_vec()));
                }
                for (place, widget) in kids {
                    let state = buttons.states[*place].clone();
                    let state = state.filter(|_| lit.contains(place));
                    let state = state.unwrap_or_else(|| b"Off".to_vec());
                    if !is_name(pdf.entry(*widget, b"AS"), &state)
                        && let Some(dict) = pdf.dict(*widget)
                    {
                        let mut widget_changed = dict.clone();
                        widget_changed.set("AS", Object::Name(state));
                        widget_changed.remove(b"PieceInfo");
                        plan.changed.insert(*widget, Rc::new(widget_changed.into()));
                    }
                }
            }
        }
        plan.changed.insert(id, Rc::new(changed.into()));
        Ok(())
    }

    /// The file with only these pages, in this order.
    fn rearrange(mut self, pages: &[usize]) -> Result<Vec<u8>> {
        let mut plan = self.plan(pages, true)?;
        let resources = if plan.omits {
            let resources = form_resources(&self.pdf, &plan.parts, &mut self.cache)?;
            let mut open = Vec::new();
            pdf::references(&resources.clone().into(), &mut |id| open.push(id));
            self.follow(&mut plan, open)?;
            Some(resources)
        } else {
            None
        };
        let order: Vec<ObjectId> = pages.iter().map(|page| self.pdf.pages[*page]).collect();
        let gone: HashSet<ObjectId> = self
            .owners
            .iter()
            .filter(|(id, owner)| **owner != Owner::Whole && plan.is_gone(&self, **id))
            .map(|(id, _)| *id)
            .collect();
        let root = self
            .pdf
            .doc
            .catalog()
            .and_then(|catalog| catalog.get(b"Pages"))
            .and_then(Object::as_reference)
            .map_err(|error| Error::invalid(error.to_string()))?;

        let mut pdf = self.pdf;
        leftovers::relabel(&mut pdf, pages);
        for (id, object) in plan.changed {
            let object = Rc::try_unwrap(object).unwrap_or_else(|shared| (*shared).clone());
            pdf.doc.objects.insert(id, object);
        }
        if let Some(resources) = resources {
            leftovers::clean(&mut pdf, &gone, &plan.reached)?;
            trim_form(&mut pdf, &plan.parts, resources);
        }
        for page in &plan.pages {
            pdf.dict_mut(*page).set("Parent", root);
        }
        pdf.doc.objects.insert(
            root,
            tree(order.into_iter().map(Object::Reference).collect()),
        );
        for id in &gone {
            pdf.doc.objects.remove(id);
        }
        pdf.save()
    }
}

fn private_dict(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => Some(dict),
        _ => None,
    }
}

impl Plan {
    /// Whether an object belongs to what is left out.
    fn is_gone(&self, source: &Source, id: ObjectId) -> bool {
        match source.owners.get(&id) {
            None => !source.pdf.doc.objects.contains_key(&id),
            Some(Owner::Whole | Owner::LostPage) => true,
            Some(Owner::Page) => !self.pages.contains(&id),
            Some(Owner::Part) => !self.parts.contains(&id),
        }
    }
}

pub fn is_name(object: &Object, name: &[u8]) -> bool {
    object.as_name().is_ok_and(|given| given == name)
}

/// A page with what it has from its place in the tree. Its parent is set later.
fn settled(pdf: &Pdf, id: ObjectId) -> Dictionary {
    let mut page = pdf.dict(id).cloned().unwrap_or_default();
    for key in INHERITED {
        if let Some(value) = pdf.inherited(id, key) {
            page.set(key, value.clone());
        }
    }
    page.set("Type", "Page");
    page.remove(b"Parent");
    page
}

impl Buttons {
    fn read(pdf: &Pdf, field: ObjectId, buttons: &[Object]) -> Result<Self> {
        let widgets: Vec<ObjectId> = buttons
            .iter()
            .map(|button| button.as_reference().unwrap_or_default())
            .collect();
        let entry = |key: &[u8]| {
            let state = pdf::state(pdf.resolve(pdf.inherited(field, key)?))?;
            (state != b"Off").then_some(state)
        };
        let states: Vec<Option<Vec<u8>>> = widgets
            .iter()
            .map(|widget| forms::on_state(pdf, *widget))
            .collect();
        let default = entry(b"DV").map(<[u8]>::to_vec);
        let same = states
            .iter()
            .filter(|state| state.is_some() && **state == default);
        if same.count() > 1 && forms::are_apart(pdf, field) {
            return Err(Error::invalid(
                "Several buttons of a form field have the same name, and it is not clear which is the default.",
            ));
        }
        let lit = match entry(b"V") {
            Some(state) => forms::lit(pdf, field, &widgets, state)?,
            None => Vec::new(),
        };
        Ok(Self {
            states,
            lit: (!lit.is_empty()).then_some(lit),
            default,
        })
    }
}

fn uncertain() -> Error {
    Error::invalid(
        "The PDF has a drawing that cannot be read, so it is not certain that nothing of the other pages would stay.",
    )
}

/// Whether a list of resources has anything in it.
fn has_names(doc: &Document, resources: &Dictionary) -> bool {
    resources.iter().any(|(kind, group)| {
        kind != b"ProcSet"
            && !matches!(pdf::resolve(doc, group), Object::Dictionary(group) if group.is_empty())
    })
}

/// The looks of an annotation that use the resources of its page or its form.
fn looks_without_resources(pdf: &Pdf, id: ObjectId) -> Vec<&Stream> {
    let mut found = Vec::new();
    if let Ok(looks) = pdf.entry(id, b"AP").as_dict() {
        for (_, look) in looks {
            match pdf.resolve(look) {
                Object::Stream(look) => found.push(look),
                // One for each state.
                Object::Dictionary(states) => {
                    found.extend(
                        states
                            .iter()
                            .filter_map(|(_, look)| pdf.resolve(look).as_stream().ok()),
                    );
                }
                _ => {}
            }
        }
    }
    found.retain(|look| !look.dict.has(b"Resources"));
    found
}

/// The resources that the parts of a form name, out of those that all parts share.
fn form_resources(pdf: &Pdf, parts: &HashSet<ObjectId>, cache: &mut Cache) -> Result<Dictionary> {
    let shared = pdf
        .form()
        .and_then(|form| Some((form, lookup(&pdf.doc, form, b"DR").as_dict().ok()?)));
    let Some((form, shared)) = shared else {
        return Ok(Dictionary::new());
    };
    let mut read = || {
        let mut names = Names::default();
        for dict in parts
            .iter()
            .filter_map(|part| pdf.dict(*part))
            .chain([form])
        {
            if let Ok(appearance) = lookup(&pdf.doc, dict, b"DA").as_str() {
                names.read(appearance)?;
            }
        }
        for part in parts {
            for look in looks_without_resources(pdf, *part) {
                names.read(&pdf::unpack(&pdf.doc, look).ok_or(Unknown)?)?;
            }
        }
        used::trim_resources(&pdf.doc, shared, names, cache)
    };
    let mut resources = read().map_err(|Unknown| uncertain())?;
    if let Ok(encodings) = shared.get(b"Encoding") {
        resources.set("Encoding", encodings.clone());
    }
    Ok(resources)
}

/// Takes what belongs to other pages out of the entries of the form.
fn trim_form(pdf: &mut Pdf, parts: &HashSet<ObjectId>, resources: Dictionary) {
    if pdf.form().is_none() {
        return;
    }
    let lists: Vec<(&str, Vec<Object>)> = ["Fields", "CO"]
        .into_iter()
        .filter_map(|key| {
            let list = lookup(&pdf.doc, pdf.form()?, key.as_bytes())
                .as_array()
                .ok()?;
            let stays = |item: &&Object| item.as_reference().is_ok_and(|id| parts.contains(&id));
            Some((key, list.iter().filter(stays).cloned().collect()))
        })
        .collect();
    let form = pdf.form_mut();
    for (key, list) in lists {
        form.set(key, list);
    }
    if form.has(b"DR") {
        form.set("DR", resources);
    }
    // A second description of the whole form.
    form.remove(b"XFA");
    if let Ok(catalog) = pdf.doc.catalog_mut() {
        catalog.remove(b"NeedsRendering");
    }
}

/// A new document that is made of pages of others.
struct Output {
    doc: Document,
    root: ObjectId,
    /// A number that is never given to an object. Links to pages that were left out lead there,
    /// which PDF defines as nowhere.
    nowhere: ObjectId,
    pages: Vec<Object>,
    form: Form,
    layers: Vec<Dictionary>,
}

#[derive(Default)]
struct Form {
    fields: Vec<Object>,
    /// Every name that is taken, and how often it was wanted.
    names: HashMap<String, usize>,
    entries: Dictionary,
    resources: Dictionary,
}

impl Output {
    fn new() -> Self {
        let mut doc = pdf::new_document();
        Self {
            root: doc.new_object_id(),
            nowhere: doc.new_object_id(),
            doc,
            pages: Vec::new(),
            form: Form::default(),
            layers: Vec::new(),
        }
    }

    /// Adds pages with everything they need. `last` allows it to empty the source on the way,
    /// instead of holding images and fonts twice.
    fn append(&mut self, source: &mut Source, pages: &[usize], last: bool) -> Result<()> {
        let mut plan = source.plan(pages, false)?;
        // Looked up first: with `last`, copying takes the source apart.
        let form = SourceForm::read(source, &plan)?;
        if let Some(form) = &form {
            // The form can name objects that no page leads to.
            let mut open = form.fields.clone();
            for value in [&form.entries, &form.resources] {
                pdf::references(&value.clone().into(), &mut |id| open.push(id));
            }
            source.follow(&mut plan, open)?;
        }
        let layers = leftovers::layers(&source.pdf, &plan.reached)?;
        let order: Vec<ObjectId> = pages.iter().map(|page| source.pdf.pages[*page]).collect();

        // An object that is gone has no number, and all that led to it leads nowhere.
        let mut numbers: HashMap<ObjectId, ObjectId> = HashMap::new();
        let mut reached: Vec<ObjectId> = plan.reached.iter().copied().collect();
        // So that the same request gives the same file.
        reached.sort_unstable();
        for id in reached {
            numbers.insert(id, self.doc.new_object_id());
        }
        let nowhere = self.nowhere;
        let number = |id: ObjectId| numbers.get(&id).copied().unwrap_or(nowhere);
        for (id, new) in &numbers {
            let changed = plan.changed.remove(id);
            let object = match changed {
                Some(object) => {
                    if last {
                        source.pdf.doc.objects.remove(id);
                    }
                    Some(Rc::try_unwrap(object).unwrap_or_else(|shared| (*shared).clone()))
                }
                None if last => source.pdf.doc.objects.remove(id),
                None => source.pdf.doc.objects.get(id).cloned(),
            };
            if let Some(mut object) = object {
                translate(&mut object, &number);
                self.doc.objects.insert(*new, object);
            }
        }
        for page in &order {
            let page = number(*page);
            let dict = pdf::dict_mut(&mut self.doc, page);
            dict.set("Parent", self.root);
            // It counts in the structure of the source, which is not copied.
            dict.remove(b"StructParents");
            self.pages.push(page.into());
        }

        if let Some(form) = form {
            let mut lists = [
                Object::Dictionary(form.entries),
                Object::Dictionary(form.resources),
            ];
            for list in &mut lists {
                translate(list, &number);
            }
            let [Object::Dictionary(entries), Object::Dictionary(resources)] = lists else {
                unreachable!("they are dictionaries");
            };
            let fields: Vec<ObjectId> = form.fields.iter().map(|id| number(*id)).collect();
            let all: Vec<ObjectId> = plan.parts.iter().map(|id| number(*id)).collect();
            self.form
                .add(&mut self.doc, entries, resources, &fields, &all);
        }
        if let Some(layers) = layers {
            let mut layers = Object::Dictionary(layers);
            translate(&mut layers, &number);
            if let Object::Dictionary(layers) = layers {
                self.layers.push(layers);
            }
        }
        Ok(())
    }

    fn finish(mut self, largest: u64) -> Result<Vec<u8>> {
        self.doc.objects.insert(self.root, tree(self.pages));
        let mut catalog = Dictionary::new();
        catalog.set("Type", "Catalog");
        catalog.set("Pages", self.root);
        if !self.form.fields.is_empty() {
            let mut form = self.form.entries;
            form.set("Fields", self.form.fields);
            if !self.form.resources.is_empty() {
                form.set("DR", self.form.resources);
            }
            let form = self.doc.add_object(form);
            catalog.set("AcroForm", form);
        }
        if let Some(layers) = leftovers::merge_layers(self.layers) {
            catalog.set("OCProperties", layers);
        }
        let catalog = self.doc.add_object(catalog);
        self.doc.trailer.set("Root", catalog);
        pdf::save(self.doc, largest)
    }
}

/// Gives the references in an object their new numbers.
fn translate(object: &mut Object, number: &impl Fn(ObjectId) -> ObjectId) {
    match object {
        Object::Reference(id) => *id = number(*id),
        Object::Array(items) => items.iter_mut().for_each(|item| translate(item, number)),
        Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => {
            dict.iter_mut()
                .for_each(|(_, value)| translate(value, number));
        }
        _ => {}
    }
}

/// The form of a source, as far as it concerns the fields that are copied.
struct SourceForm {
    fields: Vec<ObjectId>,
    entries: Dictionary,
    resources: Dictionary,
}

impl SourceForm {
    fn read(source: &mut Source, plan: &Plan) -> Result<Option<Self>> {
        let pdf = &source.pdf;
        let Some(form) = pdf.form() else {
            return Ok(None);
        };
        let mut places: Vec<(usize, ObjectId)> = plan
            .parts
            .iter()
            .filter_map(|id| match source.form.get(id)? {
                (None, place) => Some((*place, *id)),
                _ => None,
            })
            .collect();
        places.sort_unstable();
        let fields: Vec<ObjectId> = places.into_iter().map(|(_, id)| id).collect();
        if fields.is_empty() {
            return Ok(None);
        }
        let mut entries = Dictionary::new();
        for key in ["DA", "Q", "NeedAppearances"] {
            let value = lookup(&pdf.doc, form, key.as_bytes());
            if !value.is_null() {
                entries.set(key, value.clone());
            }
        }
        let resources = if plan.omits {
            form_resources(pdf, &plan.parts, &mut source.cache)?
        } else {
            // Two levels are written out: the kind of resource, and its name.
            let mut resources = Dictionary::new();
            if let Ok(groups) = lookup(&pdf.doc, form, b"DR").as_dict() {
                for (kind, group) in groups {
                    if let Ok(group) = pdf.resolve(group).as_dict() {
                        resources.set(kind.clone(), group.clone());
                    }
                }
            }
            resources
        };
        Ok(Some(Self {
            fields,
            entries,
            resources,
        }))
    }
}

impl Form {
    /// Adds the fields of one more file. Its defaults go to the fields themselves, because those
    /// of the form as a whole can be only one file's.
    fn add(
        &mut self,
        doc: &mut Document,
        entries: Dictionary,
        resources: Dictionary,
        fields: &[ObjectId],
        all: &[ObjectId],
    ) {
        let mut renamed = Vec::new();
        for (kind, group) in resources {
            let Object::Dictionary(group) = group else {
                continue;
            };
            let mut merged = self
                .resources
                .get(&kind)
                .and_then(Object::as_dict)
                .cloned()
                .unwrap_or_default();
            for (name, value) in group {
                match merged.get(&name) {
                    Ok(present) if !same_resource(doc, present, &value) => {
                        let new = (1..=merged.len() + 1)
                            .map(|count| [&name[..], format!("_{count}").as_bytes()].concat())
                            .find(|new| !merged.has(new))
                            .unwrap_or_default();
                        merged.set(new.clone(), value);
                        if kind == b"Font" {
                            renamed.push((name, new));
                        }
                    }
                    Ok(_) => {}
                    Err(_) => merged.set(name, value),
                }
            }
            self.resources.set(kind, merged);
        }

        for id in fields {
            let field = pdf::dict_mut(doc, *id);
            for key in ["DA", "Q"] {
                if let (false, Ok(value)) = (field.has(key.as_bytes()), entries.get(key.as_bytes()))
                {
                    field.set(key, value.clone());
                }
            }
            let name = field.get(b"T").ok().and_then(pdf::text).unwrap_or_default();
            // Two fields of one name would be one field with one value.
            let mut free = name.clone();
            while self.names.contains_key(&free) {
                let wanted = self.names.entry(name.clone()).or_default();
                *wanted += 1;
                free = format!("{name}+{wanted}");
            }
            if free != name {
                field.set("T", lopdf::text_string(&free));
            }
            self.names.insert(free, 0);
            self.fields.push(Object::Reference(*id));
        }
        if !renamed.is_empty() {
            for id in all {
                if let Ok(Object::String(text, _)) = pdf::dict_mut(doc, *id).get_mut(b"DA") {
                    *text = rename_font(text, &renamed);
                }
            }
        }
        for (key, value) in entries {
            if key == b"NeedAppearances" {
                if value == Object::Boolean(true) {
                    self.entries.set(key, value);
                }
            } else if !self.entries.has(&key) {
                self.entries.set(key, value);
            }
        }
    }
}

/// Whether two resources are the same thing under the same name: one object, or a font that the
/// reader brings along itself.
fn same_resource(doc: &Document, one: &Object, other: &Object) -> bool {
    if one == other {
        return true;
    }
    let (one, other) = (pdf::resolve(doc, one), pdf::resolve(doc, other));
    let differs = |key: &[u8]| match (one, other) {
        (Object::Dictionary(one), Object::Dictionary(other)) => {
            lookup(doc, one, key) != lookup(doc, other, key)
        }
        _ => true,
    };
    let embedded = |object: &Object| {
        object
            .as_dict()
            .is_ok_and(|dict| dict.has(b"FontDescriptor") || dict.has(b"DescendantFonts"))
    };
    !embedded(one)
        && !embedded(other)
        && ![&b"BaseFont"[..], b"Subtype", b"Encoding"]
            .into_iter()
            .any(differs)
}

fn rename_font(appearance: &[u8], renamed: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut text = Vec::new();
    for part in appearance.split_inclusive(u8::is_ascii_whitespace) {
        let word = part.trim_ascii_end();
        match renamed
            .iter()
            .find(|(old, _)| word.strip_prefix(b"/") == Some(old))
        {
            Some((_, new)) => {
                text.push(b'/');
                text.extend(new);
                text.extend(&part[word.len()..]);
            }
            None => text.extend(part),
        }
    }
    text
}
