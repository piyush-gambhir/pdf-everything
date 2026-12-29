//! Merge, split, extract, reorder and remove. Pages that are left out leave the file with all that
//! belongs to them; links and form fields of the others keep working.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::error::{Error, Result};
use crate::options::PageRange;
use crate::pdf::{self, DEPTH, Pdf, lookup};

const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

pub fn merge(files: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    if files.is_empty() {
        return Err(Error::EmptyInput(
            "At least one input PDF is required".to_owned(),
        ));
    }
    let mut output = Output::new();
    for file in files {
        let mut source = Source::new(&file)?;
        drop(file);
        let all: Vec<usize> = (0..source.pdf.pages.len()).collect();
        output.append(&mut source, &all, true);
    }
    output.finish()
}

/// One file for each range, or for each page.
pub fn split(file: &[u8], ranges: Option<&[PageRange]>) -> Result<Vec<Vec<u8>>> {
    let mut source = Source::new(file)?;
    let total = source.pdf.pages.len();
    let parts: Vec<Vec<usize>> = match ranges {
        Some(ranges) => ranges.iter().map(|range| range.in_order(total)).collect(),
        None => (0..total).map(|page| vec![page]).collect(),
    };
    parts
        .iter()
        .filter(|pages| !pages.is_empty())
        .map(|pages| {
            let mut output = Output::new();
            output.append(&mut source, pages, false);
            output.finish()
        })
        .collect()
}

pub fn extract(file: &[u8], range: &PageRange) -> Result<Vec<u8>> {
    let mut source = Source::new(file)?;
    let pages = range.as_written(source.pdf.pages.len());
    if pages.is_empty() {
        return Err(Error::EmptyInput("No valid pages selected".to_owned()));
    }
    let mut output = Output::new();
    output.append(&mut source, &pages, true);
    output.finish()
}

pub fn reorder(file: &[u8], order: &[u64]) -> Result<Vec<u8>> {
    let mut source = Source::new(file)?;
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
    let mut output = Output::new();
    output.append(&mut source, &pages, true);
    output.finish()
}

/// Works on the file as it is, so that its outline, title and settings stay.
pub fn remove(file: &[u8], range: &PageRange) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let total = pdf.pages.len();
    let removed: HashSet<usize> = range.as_written(total).into_iter().collect();
    if removed.len() >= total {
        return Err(Error::EmptyInput(
            "Cannot remove all pages — at least one page must remain".to_owned(),
        ));
    }

    let mut dropped = HashSet::new();
    let mut kept = HashSet::new();
    let mut order = Vec::new();
    for (index, page) in pdf.pages.iter().enumerate() {
        let belongs = belongings(&pdf, *page);
        if removed.contains(&index) {
            dropped.insert(*page);
            dropped.extend(belongs);
        } else {
            order.push(*page);
            kept.insert(*page);
            kept.extend(belongs);
        }
    }
    dropped.retain(|id| !kept.contains(id));

    let root = pdf
        .doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(|error| Error::invalid(error.to_string()))?;
    for page in &order {
        settle(&mut pdf, *page, root);
    }
    pdf.doc.objects.insert(
        root,
        tree(order.into_iter().map(Object::Reference).collect()),
    );
    prune_structure(&mut pdf, &dropped);
    for id in &dropped {
        pdf.doc.objects.remove(id);
    }
    // Lists of fields cannot hold the empty references that the target of a link can be.
    for object in pdf.doc.objects.values_mut() {
        forget_kids(object, &dropped);
    }
    if let Ok(Object::Dictionary(form)) = pdf
        .doc
        .catalog_mut()
        .and_then(|catalog| catalog.get_mut(b"AcroForm"))
    {
        forget(form, &[b"Fields", b"CO"], &dropped);
    }
    pdf::sweep(&mut pdf.doc);
    pdf.save()
}

fn forget_kids(object: &mut Object, dropped: &HashSet<ObjectId>) {
    match object {
        Object::Dictionary(dict) => forget(dict, &[b"Kids", b"Fields", b"CO"], dropped),
        // A list that is an object of its own.
        Object::Array(items) if items.iter().all(|item| item.as_reference().is_ok()) => {
            forget_in(items, dropped);
        }
        _ => {}
    }
}

fn forget(dict: &mut Dictionary, keys: &[&[u8]], dropped: &HashSet<ObjectId>) {
    for key in keys {
        if let Ok(Object::Array(items)) = dict.get_mut(key) {
            forget_in(items, dropped);
        }
    }
}

fn forget_in(items: &mut Vec<Object>, dropped: &HashSet<ObjectId>) {
    items.retain(|item| {
        item.as_reference()
            .map_or(true, |id| !dropped.contains(&id))
    });
}

fn tree(kids: Vec<Object>) -> Object {
    let mut root = Dictionary::new();
    root.set("Type", "Pages");
    root.set("Count", kids.len() as i64);
    root.set("Kids", kids);
    root.into()
}

/// Gives a page what it had from its place in the tree, and a new parent.
fn settle(pdf: &mut Pdf, page: ObjectId, parent: ObjectId) {
    let entries: Vec<(&[u8], Object)> = INHERITED
        .iter()
        .filter_map(|key| Some((*key, pdf.inherited(page, key)?.clone())))
        .collect();
    let dict = pdf.dict_mut(page);
    for (key, value) in entries {
        dict.set(key, value);
    }
    dict.set("Type", "Page");
    dict.set("Parent", parent);
}

/// The annotations of a page and the form fields its widgets are part of.
fn belongings(pdf: &Pdf, page: ObjectId) -> Vec<ObjectId> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for annotation in pdf.annotations(page) {
        let mut next = Some(annotation);
        while let Some(id) = next {
            let Some(dict) = pdf.dict(id) else { break };
            if dict.has_type(b"Page") || dict.has_type(b"Pages") || !seen.insert(id) {
                break;
            }
            found.push(id);
            next = dict.get(b"Parent").and_then(Object::as_reference).ok();
        }
    }
    found
}

/// Takes the parts of the document structure out that describe removed pages: they can repeat the
/// text of a page, or describe its pictures.
fn prune_structure(pdf: &mut Pdf, dropped: &HashSet<ObjectId>) {
    let Some(root) = pdf
        .doc
        .catalog()
        .and_then(|catalog| catalog.get(b"StructTreeRoot"))
        .and_then(Object::as_reference)
        .ok()
    else {
        return;
    };
    let kids = |pdf: &Pdf, id: ObjectId| -> Vec<Object> {
        let Some(kids) = pdf.dict(id).and_then(|dict| dict.get(b"K").ok()) else {
            return Vec::new();
        };
        match pdf.resolve(kids) {
            Object::Array(items) => items.clone(),
            Object::Null => Vec::new(),
            _ => vec![kids.clone()],
        }
    };
    let mut order = vec![root];
    let mut seen = HashSet::from([root]);
    let mut at = 0;
    while let Some(id) = order.get(at).copied() {
        at += 1;
        for kid in kids(pdf, id) {
            if let Ok(kid) = kid.as_reference()
                && pdf.dict(kid).is_some()
                && seen.insert(kid)
            {
                order.push(kid);
            }
        }
    }

    let mut gone: HashSet<ObjectId> = HashSet::new();
    let is_dropped = |dict: &Dictionary, key: &[u8]| {
        dict.get(key)
            .and_then(Object::as_reference)
            .is_ok_and(|id| dropped.contains(&id))
    };
    // Children come after their parents in `order`, so this meets them first.
    for id in order.into_iter().rev() {
        let on_dropped = pdf.dict(id).is_some_and(|dict| is_dropped(dict, b"Pg"));
        let before = kids(pdf, id);
        let after: Vec<Object> = before
            .iter()
            .filter(|kid| match kid {
                Object::Integer(_) => !on_dropped,
                Object::Reference(kid) => !gone.contains(kid) && !dropped.contains(kid),
                // Marked content or an annotation, which can name a page of its own.
                Object::Dictionary(dict) => {
                    !is_dropped(dict, b"Obj")
                        && !is_dropped(dict, b"Pg")
                        && (dict.has(b"Pg") || !on_dropped)
                }
                _ => true,
            })
            .cloned()
            .collect();
        let emptied = after.is_empty() && (!before.is_empty() || on_dropped);
        if emptied && id != root {
            gone.insert(id);
        } else if after.len() != before.len() {
            pdf.dict_mut(id).set("K", after);
        }
    }
    for id in gone {
        pdf.doc.objects.remove(&id);
    }
}

/// A file that pages are taken from.
struct Source {
    pdf: Pdf,
    belongings: Vec<Vec<ObjectId>>,
    /// Objects that describe the document as a whole, never one of its pages.
    whole: HashSet<ObjectId>,
}

impl Source {
    fn new(file: &[u8]) -> Result<Self> {
        let mut pdf = Pdf::load(file)?;
        resolve_destinations(&mut pdf);
        let belongings = pdf
            .pages
            .iter()
            .map(|page| belongings(&pdf, *page))
            .collect();
        let whole = pdf
            .doc
            .objects
            .iter()
            .filter(|(_, object)| {
                object.as_dict().is_ok_and(|dict| {
                    dict.has_type(b"Pages")
                        || dict.has_type(b"Catalog")
                        || dict.has_type(b"StructTreeRoot")
                })
            })
            .map(|(id, _)| *id)
            .collect();
        Ok(Self {
            pdf,
            belongings,
            whole,
        })
    }
}

fn is_name(object: &Object, name: &[u8]) -> bool {
    object.as_name().is_ok_and(|given| given == name)
}

/// Writes out the targets of links that have names, because the list of names is not copied.
fn resolve_destinations(pdf: &mut Pdf) {
    let name_of = |object: &Object| match object {
        Object::Name(name) | Object::String(name, _) => Some(name.clone()),
        _ => None,
    };
    let mut links: Vec<(ObjectId, Vec<u8>)> = Vec::new();
    for page in &pdf.pages {
        for id in pdf.annotations(*page) {
            let action = pdf.entry(id, b"A").as_dict().ok();
            let target = match action {
                Some(action) if is_name(lookup(&pdf.doc, action, b"S"), b"GoTo") => {
                    lookup(&pdf.doc, action, b"D")
                }
                _ => pdf.entry(id, b"Dest"),
            };
            if let Some(name) = name_of(target) {
                links.push((id, name));
            }
        }
    }
    if links.is_empty() {
        return;
    }
    let targets = named_destinations(pdf);
    for (id, name) in links {
        if let Some(target) = targets.get(&name) {
            let link = pdf.dict_mut(id);
            link.remove(b"A");
            link.set("Dest", target.clone());
        }
    }
}

fn named_destinations(pdf: &Pdf) -> HashMap<Vec<u8>, Object> {
    let mut targets = HashMap::new();
    let mut add = |name: &[u8], value: &Object| {
        let target = match pdf.resolve(value) {
            Object::Dictionary(dict) => lookup(&pdf.doc, dict, b"D"),
            other => other,
        };
        if target.as_array().is_ok() {
            targets
                .entry(name.to_vec())
                .or_insert_with(|| target.clone());
        }
    };
    let Ok(catalog) = pdf.doc.catalog() else {
        return targets;
    };
    if let Ok(old) = lookup(&pdf.doc, catalog, b"Dests").as_dict() {
        for (name, value) in old {
            add(name, value);
        }
    }
    if let Ok(names) = lookup(&pdf.doc, catalog, b"Names").as_dict() {
        let mut open = vec![(lookup(&pdf.doc, names, b"Dests"), 0)];
        let mut nodes = 0;
        while let Some((node, depth)) = open.pop() {
            nodes += 1;
            let Ok(node) = node.as_dict() else { continue };
            if depth > DEPTH || nodes > pdf.doc.objects.len() + 1 {
                break;
            }
            if let Ok(pairs) = lookup(&pdf.doc, node, b"Names").as_array() {
                for pair in pairs.as_chunks::<2>().0 {
                    if let Ok(name) = pdf.resolve(&pair[0]).as_str() {
                        add(name, &pair[1]);
                    }
                }
            }
            if let Ok(kids) = lookup(&pdf.doc, node, b"Kids").as_array() {
                open.extend(kids.iter().map(|kid| (pdf.resolve(kid), depth + 1)));
            }
        }
    }
    targets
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
    layers: Vec<Object>,
    hidden_layers: Vec<Object>,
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
            hidden_layers: Vec::new(),
        }
    }

    /// Adds pages with everything they need. `last` allows it to empty the source on the way,
    /// instead of holding images and fonts twice.
    fn append(&mut self, source: &mut Source, pages: &[usize], last: bool) {
        let chosen: HashSet<ObjectId> = pages.iter().map(|page| source.pdf.pages[*page]).collect();
        let belong: HashSet<ObjectId> = pages
            .iter()
            .flat_map(|page| source.belongings[*page].iter().copied())
            .collect();
        let absent: HashSet<ObjectId> = source
            .pdf
            .pages
            .iter()
            .filter(|page| !chosen.contains(page))
            .chain(
                source
                    .belongings
                    .iter()
                    .flatten()
                    .filter(|id| !belong.contains(id)),
            )
            .chain(source.whole.iter())
            .copied()
            .collect();
        for page in &chosen {
            // No object has the number 0. The new parent follows below.
            settle(&mut source.pdf, *page, (0, 0));
        }

        // Looked up first: with `last`, copying takes the source apart.
        let form = SourceForm::read(&source.pdf, &belong);
        let layers = SourceLayers::read(&source.pdf);

        let mut copy = Copy {
            from: &mut source.pdf.doc,
            to: &mut self.doc,
            numbers: HashMap::new(),
            open: Vec::new(),
            absent: &absent,
            nowhere: self.nowhere,
            last,
        };
        for page in pages {
            let page = source.pdf.pages[*page];
            self.pages.push(copy.number(page).into());
        }
        copy.run();
        for page in &chosen {
            let page = copy.number(*page);
            pdf::dict_mut(copy.to, page).set("Parent", self.root);
        }

        if let Some(mut form) = form {
            for value in form.entries.iter_mut().chain(form.resources.iter_mut()) {
                copy.translate(value.1);
            }
            let fields: Vec<ObjectId> = form.fields.iter().map(|id| copy.number(*id)).collect();
            let all: Vec<ObjectId> = belong.iter().map(|id| copy.number(*id)).collect();
            copy.run();
            for id in &all {
                forget_kids_leading_to(pdf::dict_mut(copy.to, *id), self.nowhere);
            }
            self.form
                .add(copy.to, form.entries, form.resources, &fields, &all);
        }
        let used = |id: &ObjectId| copy.numbers.get(id).map(|id| Object::Reference(*id));
        self.layers.extend(layers.all.iter().filter_map(used));
        self.hidden_layers
            .extend(layers.hidden.iter().filter_map(used));
    }

    fn finish(mut self) -> Result<Vec<u8>> {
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
        if !self.layers.is_empty() {
            let mut config = Dictionary::new();
            config.set("Order", self.layers.clone());
            config.set("OFF", self.hidden_layers);
            let mut layers = Dictionary::new();
            layers.set("OCGs", self.layers);
            layers.set("D", config);
            catalog.set("OCProperties", layers);
        }
        let catalog = self.doc.add_object(catalog);
        self.doc.trailer.set("Root", catalog);
        pdf::save(self.doc)
    }
}

fn forget_kids_leading_to(dict: &mut Dictionary, nowhere: ObjectId) {
    if let Ok(Object::Array(kids)) = dict.get_mut(b"Kids") {
        kids.retain(|kid| *kid != Object::Reference(nowhere));
    }
}

/// Copies objects from one document to another, with all that they lead to.
struct Copy<'a> {
    from: &'a mut Document,
    to: &'a mut Document,
    numbers: HashMap<ObjectId, ObjectId>,
    open: Vec<ObjectId>,
    absent: &'a HashSet<ObjectId>,
    nowhere: ObjectId,
    last: bool,
}

impl Copy<'_> {
    /// The number an object has in the new document; it is copied by the next `run`.
    fn number(&mut self, id: ObjectId) -> ObjectId {
        if let Some(number) = self.numbers.get(&id) {
            return *number;
        }
        if self.absent.contains(&id) || !self.from.objects.contains_key(&id) {
            return self.nowhere;
        }
        let number = self.to.new_object_id();
        self.numbers.insert(id, number);
        self.open.push(id);
        number
    }

    fn translate(&mut self, object: &mut Object) {
        match object {
            Object::Reference(id) => *id = self.number(*id),
            Object::Array(items) => {
                for item in items {
                    self.translate(item);
                }
            }
            Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => {
                for (_, value) in dict.iter_mut() {
                    self.translate(value);
                }
            }
            _ => {}
        }
    }

    fn run(&mut self) {
        while let Some(id) = self.open.pop() {
            let object = if self.last {
                self.from.objects.remove(&id)
            } else {
                self.from.objects.get(&id).cloned()
            };
            if let (Some(mut object), Some(number)) = (object, self.numbers.get(&id).copied()) {
                self.translate(&mut object);
                self.to.objects.insert(number, object);
            }
        }
    }
}

/// The form of a source, as far as it concerns the fields that are copied.
struct SourceForm {
    fields: Vec<ObjectId>,
    entries: Dictionary,
    resources: Dictionary,
}

impl SourceForm {
    fn read(pdf: &Pdf, belong: &HashSet<ObjectId>) -> Option<Self> {
        let form = lookup(&pdf.doc, pdf.doc.catalog().ok()?, b"AcroForm")
            .as_dict()
            .ok()?;
        let fields: Vec<ObjectId> = lookup(&pdf.doc, form, b"Fields")
            .as_array()
            .ok()?
            .iter()
            .filter_map(|field| field.as_reference().ok())
            .filter(|id| belong.contains(id))
            .collect();
        if fields.is_empty() {
            return None;
        }
        let mut entries = Dictionary::new();
        for key in ["DA", "Q", "NeedAppearances"] {
            let value = lookup(&pdf.doc, form, key.as_bytes());
            if !value.is_null() {
                entries.set(key, value.clone());
            }
        }
        // Two levels are written out: the kind of resource, and its name.
        let mut resources = Dictionary::new();
        if let Ok(groups) = lookup(&pdf.doc, form, b"DR").as_dict() {
            for (kind, group) in groups {
                if let Ok(group) = pdf.resolve(group).as_dict() {
                    resources.set(kind.clone(), group.clone());
                }
            }
        }
        Some(Self {
            fields,
            entries,
            resources,
        })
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

/// The layers of a source. Without them all would show, also those that are off.
#[derive(Default)]
struct SourceLayers {
    all: Vec<ObjectId>,
    hidden: Vec<ObjectId>,
}

impl SourceLayers {
    fn read(pdf: &Pdf) -> Self {
        let Ok(layers) = pdf
            .doc
            .catalog()
            .and_then(|catalog| lookup(&pdf.doc, catalog, b"OCProperties").as_dict())
        else {
            return Self::default();
        };
        let list = |dict: &Dictionary, key: &[u8]| -> Vec<ObjectId> {
            lookup(&pdf.doc, dict, key)
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_reference().ok())
                        .collect()
                })
                .unwrap_or_default()
        };
        let all = list(layers, b"OCGs");
        let hidden = lookup(&pdf.doc, layers, b"D")
            .as_dict()
            .map(|config| {
                let on = list(config, b"ON");
                let off = list(config, b"OFF");
                let all_off = is_name(lookup(&pdf.doc, config, b"BaseState"), b"OFF");
                all.iter()
                    .filter(|id| off.contains(id) || (all_off && !on.contains(id)))
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        Self { all, hidden }
    }
}
