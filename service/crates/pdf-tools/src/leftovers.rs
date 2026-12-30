//! What a document says about its pages in other places: its outline, names of places, labels,
//! structure, layers and data of programs. When a page goes, this goes too.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId, Stream};

use crate::error::{Error, Result};
use crate::links;
use crate::organize::is_name;
use crate::pdf::{DEPTH, Pdf, lookup, unpack};

/// Takes out what belongs to objects that are gone, before they are removed. `reached` is what the
/// pages that stay lead to.
pub fn clean(pdf: &mut Pdf, gone: &HashSet<ObjectId>, reached: &HashSet<ObjectId>) -> Result<()> {
    let targets = named_destinations(pdf);
    clean_structure(pdf, gone);
    clean_outline(pdf, gone, &targets);
    // While the names of places on removed pages are still known.
    links::settle(pdf, gone, false)?;
    clean_names(pdf, gone);
    let layers = layers(pdf, reached)?;
    let metadata = pdf
        .doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Metadata"))
        .and_then(Object::as_reference)
        .ok();
    let keeps_metadata = metadata.is_none_or(|id| without_thumbnails(pdf, id));
    if let Ok(catalog) = pdf.doc.catalog_mut() {
        if catalog.has(b"OCProperties") {
            match layers {
                Some(layers) => catalog.set("OCProperties", layers),
                None => {
                    catalog.remove(b"OCProperties");
                }
            }
        }
        if !keeps_metadata {
            catalog.remove(b"Metadata");
        }
        // Data that programs keep for themselves, stories over several pages, and what a tool that
        // saves websites knows about them.
        for key in [b"PieceInfo" as &[u8], b"Threads", b"SpiderInfo"] {
            catalog.remove(key);
        }
    }
    Ok(())
}

/// The places that have names. Names and texts are different lists.
#[derive(Default)]
pub struct Destinations {
    names: HashMap<Vec<u8>, Object>,
    texts: HashMap<Vec<u8>, Object>,
}

impl Destinations {
    /// The place that a name stands for.
    pub fn of(&self, pdf: &Pdf, name: &Object) -> Option<Object> {
        match pdf.resolve(name) {
            Object::Name(name) => self.names.get(name),
            // Readers look in the older list as well.
            Object::String(text, _) => self.texts.get(text).or_else(|| self.names.get(text)),
            _ => None,
        }
        .cloned()
    }
}

/// The place in the value of a name: a list, or a dictionary with it.
fn place<'a>(pdf: &'a Pdf, value: &'a Object) -> &'a Object {
    match pdf.resolve(value) {
        Object::Dictionary(dict) => lookup(&pdf.doc, dict, b"D"),
        other => other,
    }
}

pub fn named_destinations(pdf: &Pdf) -> Destinations {
    let mut found = Destinations::default();
    let Ok(catalog) = pdf.doc.catalog() else {
        return found;
    };
    let is_place = |value: &Object| place(pdf, value).as_array().is_ok();
    if let Ok(old) = lookup(&pdf.doc, catalog, b"Dests").as_dict() {
        for (name, value) in old.iter().filter(|(_, value)| is_place(value)) {
            found.names.insert(name.clone(), place(pdf, value).clone());
        }
    }
    if let Ok(names) = lookup(&pdf.doc, catalog, b"Names").as_dict() {
        for (name, value) in pairs(pdf, lookup(&pdf.doc, names, b"Dests"), b"Names") {
            if let (Ok(text), true) = (pdf.resolve(name).as_str(), is_place(value)) {
                found
                    .texts
                    .entry(text.to_vec())
                    .or_insert_with(|| place(pdf, value).clone());
            }
        }
    }
    found
}

/// The entries of a tree of names or numbers in their order.
fn pairs<'a>(pdf: &'a Pdf, tree: &'a Object, key: &[u8]) -> Vec<(&'a Object, &'a Object)> {
    let mut found = Vec::new();
    let mut open = vec![(tree, 0)];
    let mut nodes = 0;
    while let Some((node, depth)) = open.pop() {
        nodes += 1;
        if depth > DEPTH || nodes > pdf.doc.objects.len() + 1 {
            break;
        }
        let Ok(node) = pdf.resolve(node).as_dict() else {
            continue;
        };
        if let Ok(list) = lookup(&pdf.doc, node, key).as_array() {
            found.extend(
                list.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[name, value]| (name, value)),
            );
        }
        if let Ok(kids) = lookup(&pdf.doc, node, b"Kids").as_array() {
            open.extend(kids.iter().rev().map(|kid| (kid, depth + 1)));
        }
    }
    found
}

/// Whether a place is on a page that is gone.
fn is_on_gone(pdf: &Pdf, value: &Object, gone: &HashSet<ObjectId>) -> bool {
    place(pdf, value)
        .as_array()
        .ok()
        .and_then(|place| place.first()?.as_reference().ok())
        .is_some_and(|page| gone.contains(&page))
}

fn clean_names(pdf: &mut Pdf, gone: &HashSet<ObjectId>) {
    let Ok(catalog) = pdf.doc.catalog() else {
        return;
    };
    let old = lookup(&pdf.doc, catalog, b"Dests")
        .as_dict()
        .ok()
        .map(|old| {
            let mut old = old.clone();
            let lost: Vec<Vec<u8>> = old
                .iter()
                .filter(|(_, value)| is_on_gone(pdf, value, gone))
                .map(|(name, _)| name.clone())
                .collect();
            for name in lost {
                old.remove(&name);
            }
            old
        });
    // Files that are attached to a comment on a page can be in the list of the document, too.
    let mut attached = HashSet::new();
    for id in gone {
        if let Some(file) = pdf.dict(*id).and_then(|dict| dict.get(b"FS").ok()) {
            attached.extend(file.as_reference().ok());
        }
    }
    let names = lookup(&pdf.doc, catalog, b"Names")
        .as_dict()
        .ok()
        .map(|names| {
            let mut names = names.clone();
            for key in ["Dests", "Pages", "EmbeddedFiles"] {
                let all = pairs(pdf, lookup(&pdf.doc, &names, key.as_bytes()), b"Names");
                let rest: Vec<Object> = all
                    .iter()
                    .filter(|(_, value)| {
                        let leads_to = |ids: &HashSet<ObjectId>| {
                            value.as_reference().is_ok_and(|id| ids.contains(&id))
                        };
                        !is_on_gone(pdf, value, gone) && !leads_to(gone) && !leads_to(&attached)
                    })
                    .flat_map(|(name, value)| [(*name).clone(), (*value).clone()])
                    .collect();
                if rest.len() < all.len() * 2 {
                    let mut tree = Dictionary::new();
                    tree.set("Names", rest);
                    names.set(key, tree);
                }
            }
            names.remove(b"IDS");
            names.remove(b"URLS");
            names
        });
    if let Ok(catalog) = pdf.doc.catalog_mut() {
        if let Some(old) = old {
            catalog.set("Dests", old);
        }
        if let Some(names) = names {
            catalog.set("Names", names);
        }
    }
}

/// An entry of the outline.
struct Item {
    id: ObjectId,
    inside: Vec<usize>,
    /// Whether it leads to a page that is gone.
    lost: bool,
    leads: bool,
    closed: bool,
}

/// Takes the entries out that lead to pages that are gone. What was inside one of them moves up.
fn clean_outline(pdf: &mut Pdf, gone: &HashSet<ObjectId>, targets: &Destinations) {
    let Some(root) = pdf
        .doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Outlines"))
        .and_then(Object::as_reference)
        .ok()
    else {
        return;
    };
    let mut items = vec![Item {
        id: root,
        inside: Vec::new(),
        lost: false,
        leads: true,
        closed: false,
    }];
    let mut seen = HashSet::from([root]);
    let mut at = 0;
    while at < items.len() {
        let mut next = pdf
            .dict(items[at].id)
            .and_then(|item| item.get(b"First").ok()?.as_reference().ok());
        while let Some(id) = next {
            let Some(dict) = pdf.dict(id) else { break };
            if !seen.insert(id) {
                break;
            }
            let action = lookup(&pdf.doc, dict, b"A").as_dict().ok();
            let target = match action {
                Some(action) if is_name(lookup(&pdf.doc, action, b"S"), b"GoTo") => {
                    lookup(&pdf.doc, action, b"D")
                }
                _ => lookup(&pdf.doc, dict, b"Dest"),
            };
            let element = dict.get(b"SE").and_then(Object::as_reference).ok();
            // Parts of the structure of removed pages have gone already.
            let lost_element = element.is_some_and(|id| pdf.dict(id).is_none());
            let named = targets.of(pdf, target);
            items.push(Item {
                id,
                inside: Vec::new(),
                lost: lost_element || is_on_gone(pdf, named.as_ref().unwrap_or(target), gone),
                leads: action.is_some() || !target.is_null() || element.is_some(),
                closed: lookup(&pdf.doc, dict, b"Count")
                    .as_i64()
                    .is_ok_and(|count| count < 0),
            });
            let index = items.len() - 1;
            items[at].inside.push(index);
            next = pdf
                .dict(id)
                .and_then(|item| item.get(b"Next").ok()?.as_reference().ok());
        }
        at += 1;
    }
    // Those inside come after the one they are in, so this meets them first.
    let mut visible = vec![0_i64; items.len()];
    for at in (0..items.len()).rev() {
        let before = std::mem::take(&mut items[at].inside);
        let had_some = !before.is_empty();
        let inside: Vec<usize> = before
            .into_iter()
            .flat_map(|kid| {
                if items[kid].lost {
                    items[kid].inside.clone()
                } else {
                    vec![kid]
                }
            })
            .collect();
        // A heading for others that are gone.
        items[at].lost |= had_some && inside.is_empty() && !items[at].leads;
        visible[at] = inside
            .iter()
            .map(|kid| 1 + if items[*kid].closed { 0 } else { visible[*kid] })
            .sum();
        items[at].inside = inside;
    }
    if items[0].inside.is_empty() {
        if let Ok(catalog) = pdf.doc.catalog_mut() {
            catalog.remove(b"Outlines");
        }
        return;
    }
    let mut open = vec![0];
    while let Some(at) = open.pop() {
        let ids: Vec<ObjectId> = items[at].inside.iter().map(|kid| items[*kid].id).collect();
        let dict = pdf.dict_mut(items[at].id);
        for key in [b"First" as &[u8], b"Last", b"Count"] {
            dict.remove(key);
        }
        if let (Some(first), Some(last)) = (ids.first(), ids.last()) {
            dict.set("First", *first);
            dict.set("Last", *last);
            let count = visible[at];
            dict.set("Count", if items[at].closed { -count } else { count });
        }
        for (index, id) in ids.iter().enumerate() {
            let dict = pdf.dict_mut(*id);
            dict.set("Parent", items[at].id);
            for (key, neighbour) in [("Prev", index.checked_sub(1)), ("Next", Some(index + 1))] {
                match neighbour.and_then(|at| ids.get(at)) {
                    Some(neighbour) => dict.set(key, *neighbour),
                    None => {
                        dict.remove(key.as_bytes());
                    }
                }
            }
        }
        open.extend(&items[at].inside);
    }
}

/// Texts of an element that stand for all that is inside it.
const DESCRIPTIONS: [&[u8]; 4] = [b"ActualText", b"Alt", b"E", b"T"];

/// Takes the parts of the document structure out that describe pages that are gone: they can
/// repeat the text of a page, or describe its pictures.
fn clean_structure(pdf: &mut Pdf, gone: &HashSet<ObjectId>) {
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
        // The number of marked content can be an object of its own.
        let written_out = |kid: &Object| match pdf.resolve(kid) {
            number @ Object::Integer(_) => number.clone(),
            _ => kid.clone(),
        };
        match pdf.resolve(kids) {
            Object::Array(items) => items.iter().map(written_out).collect(),
            Object::Null => Vec::new(),
            _ => vec![written_out(kids)],
        }
    };
    // Each element with the page it is on, which it can have from one above.
    let page_of = |pdf: &Pdf, id: ObjectId, above: Option<ObjectId>| {
        let own = pdf
            .dict(id)
            .and_then(|dict| dict.get(b"Pg").ok()?.as_reference().ok());
        own.or(above)
    };
    let mut order = vec![(root, None)];
    let mut seen = HashSet::from([root]);
    let mut at = 0;
    while let Some((id, page)) = order.get(at).copied() {
        at += 1;
        let mut inside = kids(pdf, id);
        let mut hoisted = false;
        for kid in &mut inside {
            // An element written inside its parent gets a number, like the others.
            if kid.as_dict().is_ok_and(|dict| dict.has(b"S")) {
                *kid = pdf
                    .doc
                    .add_object(std::mem::replace(kid, Object::Null))
                    .into();
                hoisted = true;
            }
            if let Ok(kid) = kid.as_reference()
                && pdf.dict(kid).is_some()
                && seen.insert(kid)
            {
                order.push((kid, page_of(pdf, kid, page)));
            }
        }
        if hoisted {
            pdf.dict_mut(id).set("K", inside);
        }
    }

    let mut lost: HashSet<ObjectId> = HashSet::new();
    let mut shortened: HashSet<ObjectId> = HashSet::new();
    let leads_to_gone = |dict: &Dictionary, key: &[u8]| {
        dict.get(key)
            .and_then(Object::as_reference)
            .is_ok_and(|id| gone.contains(&id))
    };
    // Those inside come after the one they are in, so this meets them first.
    for (id, page) in order.into_iter().rev() {
        let on_gone = page.is_some_and(|page| gone.contains(&page));
        let before = kids(pdf, id);
        let mut touched = false;
        let after: Vec<Object> = before
            .iter()
            .filter(|kid| match kid {
                Object::Integer(_) => !on_gone,
                Object::Reference(kid) => {
                    touched |= shortened.contains(kid);
                    !lost.contains(kid) && !gone.contains(kid)
                }
                // Marked content or an annotation, which can name a page of its own.
                Object::Dictionary(dict) => {
                    !leads_to_gone(dict, b"Obj")
                        && !leads_to_gone(dict, b"Pg")
                        && (dict.has(b"Pg") || !on_gone)
                }
                _ => true,
            })
            .cloned()
            .collect();
        // One that holds nothing and is on no page that stays describes nothing that is left.
        if after.is_empty() && id != root && (!before.is_empty() || on_gone || page.is_none()) {
            lost.insert(id);
            continue;
        }
        touched |= after.len() < before.len();
        if touched {
            shortened.insert(id);
            let dict = pdf.dict_mut(id);
            dict.set("K", after);
            for key in DESCRIPTIONS {
                dict.remove(key);
            }
        }
    }

    // Names of elements, by which others refer to them.
    let ids = pairs(pdf, pdf.entry(root, b"IDTree"), b"Names");
    let rest: Vec<Object> = ids
        .iter()
        .filter(|(_, value)| !value.as_reference().is_ok_and(|id| lost.contains(&id)))
        .flat_map(|(name, value)| [(*name).clone(), (*value).clone()])
        .collect();
    if rest.len() < ids.len() * 2 {
        let mut tree = Dictionary::new();
        tree.set("Names", rest);
        pdf.dict_mut(root).set("IDTree", tree);
    }
    for id in lost {
        pdf.doc.objects.remove(&id);
    }
}

/// Takes pictures of pages out of the metadata. Says no when that is not certain.
fn without_thumbnails(pdf: &mut Pdf, id: ObjectId) -> bool {
    let Some(Object::Stream(metadata)) = pdf.doc.objects.get(&id) else {
        return true;
    };
    let Some(text) = unpack(&pdf.doc, metadata) else {
        return false;
    };
    let text = String::from_utf8_lossy(&text);
    let text = match text.find("<xmp:Thumbnails") {
        Some(start) => {
            const END: &str = "</xmp:Thumbnails>";
            let Some(end) = text[start..].find(END) else {
                return false;
            };
            format!("{}{}", &text[..start], &text[start + end + END.len()..])
        }
        None => text.into_owned(),
    };
    if text.contains("Thumbnails") {
        return false;
    }
    let mut dict = metadata.dict.clone();
    dict.remove(b"Filter");
    dict.remove(b"DecodeParms");
    let metadata = Stream::new(dict, text.into_bytes());
    pdf.doc.objects.insert(id, metadata.into());
    true
}

/// Gives the pages the labels that they had before they were put in this order.
pub fn relabel(pdf: &mut Pdf, order: &[usize]) {
    let Ok(catalog) = pdf.doc.catalog() else {
        return;
    };
    let mut ranges: Vec<(usize, Dictionary)> =
        pairs(pdf, lookup(&pdf.doc, catalog, b"PageLabels"), b"Nums")
            .into_iter()
            .filter_map(|(start, label)| {
                let start = usize::try_from(pdf.resolve(start).as_i64().ok()?).ok()?;
                Some((
                    start,
                    pdf.resolve(label).as_dict().cloned().unwrap_or_default(),
                ))
            })
            .collect();
    if ranges.is_empty() {
        return;
    }
    ranges.sort_by_key(|(start, _)| *start);
    let mut labels: Vec<Object> = Vec::new();
    let mut before: Option<(usize, usize)> = None;
    for (new, old) in order.iter().enumerate() {
        let after = ranges.partition_point(|(start, _)| start <= old);
        // Pages before the first range have plain numbers.
        let range = after.checked_sub(1);
        let goes_on = before.is_some() && before == range.zip(old.checked_sub(1));
        before = range.map(|range| (range, *old));
        if goes_on {
            continue;
        }
        let mut label = Dictionary::new();
        let mut first = *old as i64 + 1;
        if let Some(range) = range {
            let (start, given) = &ranges[range];
            label = given.clone();
            let from = pdf.resolve(given.get(b"St").unwrap_or(&Object::Null));
            first = from
                .as_i64()
                .unwrap_or(1)
                .saturating_add((old - start) as i64);
        } else {
            label.set("S", "D");
        }
        label.set("St", first);
        labels.extend([Object::Integer(new as i64), label.into()]);
    }
    let mut tree = Dictionary::new();
    tree.set("Nums", labels);
    if let Ok(catalog) = pdf.doc.catalog_mut() {
        catalog.set("PageLabels", tree);
    }
}

/// The layers that the pages use, with all rules for when they show.
pub fn layers(pdf: &Pdf, reached: &HashSet<ObjectId>) -> Result<Option<Dictionary>> {
    let layers = pdf.doc.catalog().ok();
    let layers = layers.map(|catalog| lookup(&pdf.doc, catalog, b"OCProperties"));
    let Some(Ok(layers)) = layers.map(Object::as_dict) else {
        return Ok(None);
    };
    let all: HashSet<ObjectId> = lookup(&pdf.doc, layers, b"OCGs")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|layer| layer.as_reference().ok())
        .collect();
    if all.is_disjoint(reached) {
        return Ok(None);
    }
    let mut selection = Selection {
        pdf,
        all: &all,
        used: reached,
        left: pdf.doc.objects.len() * 16 + 100_000,
    };
    let selected = selection.select(&layers.clone().into(), 0);
    if selection.left == 0 {
        return Err(Error::invalid(
            "The rules for the layers of the PDF have no end.",
        ));
    }
    Ok(match selected {
        Some(Object::Dictionary(layers)) => Some(layers),
        _ => None,
    })
}

struct Selection<'a> {
    pdf: &'a Pdf,
    all: &'a HashSet<ObjectId>,
    used: &'a HashSet<ObjectId>,
    /// How many more parts may be written out: one can stand in many places.
    left: usize,
}

impl Selection<'_> {
    /// Writes a part of the rules out without the layers that are not used. `None` when nothing of
    /// it is left.
    fn select(&mut self, object: &Object, depth: usize) -> Option<Object> {
        self.left = self.left.saturating_sub(1);
        if depth > DEPTH || self.left == 0 {
            self.left = 0;
            return None;
        }
        if let Ok(id) = object.as_reference()
            && self.all.contains(&id)
        {
            return self.used.contains(&id).then(|| object.clone());
        }
        match self.pdf.resolve(object) {
            Object::Array(items) => {
                let is_layer =
                    |item: &Object| !matches!(item, Object::String(..) | Object::Name(_));
                let rest: Vec<Object> = items
                    .iter()
                    .filter_map(|item| self.select(item, depth + 1))
                    .collect();
                // A title alone, whose layers are gone.
                let is_empty = !rest.iter().any(is_layer) && items.iter().any(is_layer);
                (!is_empty || depth < 3).then(|| {
                    if is_empty {
                        Vec::new().into()
                    } else {
                        without_lonely_titles(items, rest, depth > 2).into()
                    }
                })
            }
            Object::Dictionary(dict) => {
                let mut selected = Dictionary::new();
                for (key, value) in dict {
                    if let Some(value) = self.select(value, depth + 1) {
                        selected.set(key.clone(), value);
                    }
                }
                // A rule for some layers. Without them it would be one for all.
                let is_for_some = depth > 0
                    && dict.has(b"OCGs")
                    && selected
                        .get(b"OCGs")
                        .and_then(Object::as_array)
                        .map_or(true, Vec::is_empty);
                (!is_for_some).then(|| selected.into())
            }
            other => Some(other.clone()),
        }
    }
}

/// In the order of layers, a title stands before the list it is for, or first in a list inside.
fn without_lonely_titles(before: &[Object], rest: Vec<Object>, inside: bool) -> Vec<Object> {
    if rest.len() == before.len() {
        return rest;
    }
    let mut kept = Vec::new();
    let mut items = rest.into_iter().peekable();
    while let Some(item) = items.next() {
        let is_title = matches!(item, Object::String(..));
        let is_first = inside && kept.is_empty();
        if !is_title || is_first || matches!(items.peek(), Some(Object::Array(_))) {
            kept.push(item);
        }
    }
    kept
}

/// The layers of several files in one. The rules of each stay with its own layers.
pub fn merge_layers(mut files: Vec<Dictionary>) -> Option<Dictionary> {
    if files.len() < 2 {
        return files.pop();
    }
    let mut groups = Vec::new();
    let mut together = Dictionary::new();
    let mut others: Vec<Object> = Vec::new();
    for file in &files {
        let all = list_of(file, b"OCGs");
        let config = file.get(b"D").and_then(Object::as_dict).cloned();
        let config = for_own_layers(&config.unwrap_or_default(), &all);
        // All start as on, so only those that are off are said.
        for key in ["Order", "OFF", "RBGroups", "Locked", "AS"] {
            let mut list = list_of(&together, key.as_bytes());
            list.extend(list_of(&config, key.as_bytes()));
            together.set(key, list);
        }
        // Another set of rules that people can choose, which leaves the other files alone.
        for other in list_of(file, b"Configs") {
            if let Object::Dictionary(other) = other {
                let mut other = for_own_layers(&other, &all);
                other.set("BaseState", "Unchanged");
                others.push(other.into());
            }
        }
        groups.extend(all);
    }
    let mut layers = Dictionary::new();
    layers.set("OCGs", groups);
    layers.set("D", together);
    if !others.is_empty() {
        layers.set("Configs", others);
    }
    Some(layers)
}

fn list_of(dict: &Dictionary, key: &[u8]) -> Vec<Object> {
    dict.get(key)
        .and_then(Object::as_array)
        .cloned()
        .unwrap_or_default()
}

/// A set of rules that names every layer it is for: what it leaves open means all of its file.
fn for_own_layers(config: &Dictionary, all: &[Object]) -> Dictionary {
    let mut config = config.clone();
    let base = config.get(b"BaseState").and_then(Object::as_name);
    let (starts_on, starts_off) = match base {
        Ok(b"OFF") => (false, true),
        Ok(b"Unchanged") => (false, false),
        _ => (true, false),
    };
    let (on, off) = (list_of(&config, b"ON"), list_of(&config, b"OFF"));
    // Where both name a layer, the list that changes the start counts.
    let is_off = |layer: &&Object| off.contains(layer) || (starts_off && !on.contains(layer));
    let is_on = |layer: &&Object| on.contains(layer) || starts_on;
    let (off, rest): (Vec<Object>, Vec<Object>) =
        all.iter().cloned().partition(|layer| is_off(&layer));
    let on: Vec<Object> = rest.into_iter().filter(|layer| is_on(&layer)).collect();
    config.set("ON", on);
    config.set("OFF", off);
    let mut rules = list_of(&config, b"AS");
    for rule in &mut rules {
        if let Object::Dictionary(rule) = rule
            && !rule.has(b"OCGs")
        {
            rule.set("OCGs", all.to_vec());
        }
    }
    if !rules.is_empty() {
        config.set("AS", rules);
    }
    config
}
