//! Links and buttons name places and fields by texts. A name means something else, or nothing, once
//! pages leave or files come together. Here names are replaced by what they stand for.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId};

use crate::error::{Error, Result};
use crate::leftovers::{Destinations, named_destinations};
use crate::pdf::{self, DEPTH, Pdf, lookup};

/// The flag of an action that is for all fields but those it lists.
const EXCEPT: i64 = 1;

/// What becomes of a part of a file.
enum Change {
    None,
    New(Object),
    Gone,
}

struct Links<'a> {
    pdf: &'a Pdf,
    targets: Destinations,
    /// The fields and groups of the form by their full names.
    fields: HashMap<String, ObjectId>,
    /// The fields and groups that are in no other.
    top: Vec<Object>,
    gone: &'a HashSet<ObjectId>,
    is_merged: bool,
    /// How many more actions may be looked at. One can lead to many, and each of those again.
    left: Cell<usize>,
}

/// Replaces names of places and fields. Links to a page that is `gone` do nothing any more, rather
/// than lead to another page that has the same name. In a file that becomes one of several
/// (`is_merged`), a button that is for the whole form is for the form of its own file.
pub fn settle(pdf: &mut Pdf, gone: &HashSet<ObjectId>, is_merged: bool) -> Result<()> {
    let mut changes: Vec<(ObjectId, &str, Option<Object>)> = Vec::new();
    {
        let (fields, top) = fields(pdf);
        let links = Links {
            pdf,
            targets: named_destinations(pdf),
            fields,
            top,
            gone,
            is_merged,
            left: Cell::new(pdf.doc.objects.len() * 16 + 10_000),
        };
        for (id, object) in &pdf.doc.objects {
            let Ok(dict) = object.as_dict() else { continue };
            for key in ["Dest", "A", "AA", "PA", "OpenAction"] {
                let Ok(value) = dict.get(key.as_bytes()) else {
                    continue;
                };
                let change = match key {
                    "Dest" => links.place(value),
                    "AA" => links.actions(value)?,
                    _ => match pdf.resolve(value) {
                        // The attributes of a part of the structure have the same key.
                        Object::Dictionary(dict) if !dict.has(b"S") => Change::None,
                        Object::Array(_) if key == "OpenAction" => links.place(value),
                        _ => links.action(value, 0)?,
                    },
                };
                match change {
                    Change::None => {}
                    Change::New(value) => changes.push((*id, key, Some(value))),
                    Change::Gone => changes.push((*id, key, None)),
                }
            }
        }
    }
    for (id, key, value) in changes {
        let dict = pdf.dict_mut(id);
        match value {
            Some(value) => dict.set(key, value),
            None => {
                dict.remove(key.as_bytes());
            }
        }
    }
    Ok(())
}

fn fields(pdf: &Pdf) -> (HashMap<String, ObjectId>, Vec<Object>) {
    let mut found = HashMap::new();
    let list = |object: &Object| -> Vec<ObjectId> {
        object
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_reference().ok())
            .collect()
    };
    let top = pdf
        .form()
        .map_or_else(Vec::new, |form| list(lookup(&pdf.doc, form, b"Fields")));
    let mut seen = HashSet::new();
    let mut open: Vec<(ObjectId, String)> = top.iter().map(|id| (*id, String::new())).collect();
    while let Some((id, above)) = open.pop() {
        // A widget has no name of its own.
        let Some(own) = pdf::text(pdf.entry(id, b"T")) else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        let name = if above.is_empty() {
            own
        } else {
            format!("{above}.{own}")
        };
        open.extend(
            list(pdf.entry(id, b"Kids"))
                .into_iter()
                .map(|kid| (kid, name.clone())),
        );
        found.entry(name).or_insert(id);
    }
    (found, top.into_iter().map(Object::Reference).collect())
}

impl Links<'_> {
    fn place(&self, value: &Object) -> Change {
        let named = self.targets.of(self.pdf, value);
        let place = named.as_ref().unwrap_or(value);
        let is_gone = self
            .pdf
            .resolve(place)
            .as_array()
            .ok()
            .and_then(|place| place.first()?.as_reference().ok())
            .is_some_and(|page| self.gone.contains(&page));
        match named {
            // Without a name, the number of the page that is not in the file leads nowhere.
            Some(_) if is_gone => Change::Gone,
            Some(place) => Change::New(place),
            None => Change::None,
        }
    }

    /// A list of actions by what sets them off.
    fn actions(&self, value: &Object) -> Result<Change> {
        let Ok(actions) = self.pdf.resolve(value).as_dict() else {
            return Ok(Change::None);
        };
        let mut changed = None;
        for (key, action) in actions {
            let change = self.action(action, 0)?;
            if !matches!(change, Change::None) {
                let changed = changed.get_or_insert_with(|| actions.clone());
                put(changed, key, change);
            }
        }
        Ok(changed.map_or(Change::None, |changed| Change::New(changed.into())))
    }

    /// An action with those that follow it.
    fn action(&self, value: &Object, depth: usize) -> Result<Change> {
        self.left.set(self.left.get().saturating_sub(1));
        if depth > DEPTH || self.left.get() == 0 {
            return Err(Error::invalid(
                "The actions of a link or a button in the PDF have no end.",
            ));
        }
        let action = match self.pdf.resolve(value) {
            Object::Array(actions) => {
                let mut is_changed = false;
                let mut rest = Vec::new();
                for action in actions {
                    match self.action(action, depth + 1)? {
                        Change::None => rest.push(action.clone()),
                        Change::New(action) => {
                            is_changed = true;
                            rest.push(action);
                        }
                        Change::Gone => is_changed = true,
                    }
                }
                return Ok(match (is_changed, rest.is_empty()) {
                    (false, _) => Change::None,
                    (true, true) => Change::Gone,
                    (true, false) => Change::New(rest.into()),
                });
            }
            Object::Dictionary(action) => action,
            _ => return Ok(Change::None),
        };
        let entry = |key: &[u8]| lookup(&self.pdf.doc, action, key);
        let next = match action.get(b"Next") {
            Ok(next) => self.action(next, depth + 1)?,
            Err(_) => Change::None,
        };
        let (key, own): (&[u8], Change) = match entry(b"S").as_name().unwrap_or_default() {
            b"GoTo" => (
                b"D",
                action.get(b"D").map_or(Change::None, |at| self.place(at)),
            ),
            b"ResetForm" | b"SubmitForm" => (b"Fields", self.form_action(action)?),
            b"Hide" => (b"T", self.named_fields(entry(b"T"))),
            _ => (b"", Change::None),
        };
        if matches!(own, Change::Gone) {
            // What follows still happens.
            let next = match (next, action.get(b"Next")) {
                (Change::None, Ok(next)) => next.clone(),
                (Change::New(next), _) => next,
                _ => return Ok(Change::Gone),
            };
            return Ok(self.first_of(&next).map_or(Change::Gone, Change::New));
        }
        if matches!((&own, &next), (Change::None, Change::None)) {
            return Ok(Change::None);
        }
        let mut changed = action.clone();
        put(&mut changed, key, own);
        put(&mut changed, b"Next", next);
        Ok(Change::New(changed.into()))
    }

    /// One action that stands for a list of them: the first, followed by the others. Only what
    /// follows an action can be a list.
    fn first_of(&self, actions: &Object) -> Option<Object> {
        let Object::Array(list) = self.pdf.resolve(actions) else {
            return Some(actions.clone());
        };
        let (first, rest) = list.split_first()?;
        if rest.is_empty() {
            return Some(first.clone());
        }
        let mut first = self.pdf.resolve(first).as_dict().ok()?.clone();
        let mut after = match first.get(b"Next") {
            Ok(own) => match self.pdf.resolve(own) {
                Object::Array(own) => own.clone(),
                _ => vec![own.clone()],
            },
            Err(_) => Vec::new(),
        };
        after.extend(rest.iter().cloned());
        first.set("Next", after);
        Some(first.into())
    }

    fn form_action(&self, action: &Dictionary) -> Result<Change> {
        let flags = lookup(&self.pdf.doc, action, b"Flags").as_i64();
        if self.is_merged && flags.unwrap_or(0) & EXCEPT != 0 {
            return Err(Error::invalid(
                "A button of a form is for all fields but some. In a merged file it would reach the other forms, too.",
            ));
        }
        let listed = lookup(&self.pdf.doc, action, b"Fields");
        if listed.as_array().is_ok_and(|fields| !fields.is_empty()) {
            return Ok(self.named_fields(listed));
        }
        Ok(if self.is_merged && !self.top.is_empty() {
            Change::New(self.top.clone().into())
        } else {
            Change::None
        })
    }

    /// Fields that are named by a text, as references. A name that no field has is left out: in
    /// another file it could be that of one.
    fn named_fields(&self, value: &Object) -> Change {
        let single = std::slice::from_ref(value);
        let items = value.as_array().map_or(single, Vec::as_slice);
        if !items
            .iter()
            .any(|item| self.pdf.resolve(item).as_str().is_ok())
        {
            return Change::None;
        }
        let known: Vec<Object> = items
            .iter()
            .filter_map(|item| match pdf::text(self.pdf.resolve(item)) {
                Some(name) => self.fields.get(&name).copied().map(Object::Reference),
                None => Some(item.clone()),
            })
            .collect();
        if known.is_empty() {
            Change::Gone
        } else {
            Change::New(known.into())
        }
    }
}

fn put(dict: &mut Dictionary, key: &[u8], change: Change) {
    match change {
        Change::None => {}
        Change::New(value) => dict.set(key, value),
        Change::Gone => {
            dict.remove(key);
        }
    }
}
