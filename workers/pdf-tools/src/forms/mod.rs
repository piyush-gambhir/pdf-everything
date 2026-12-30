//! Interactive forms: list the fields, fill them, and turn them into plain page content.

mod appearance;
mod layout;
mod shown;

use std::collections::{HashMap, HashSet, VecDeque};

use lopdf::{Dictionary, Object, ObjectId};
use serde::{Deserialize, Serialize};

use self::appearance::Artist;
use crate::error::{Error, Result};
use crate::fonts::{FontFiles, Pen};
use crate::operations::Output;
use crate::ops::Ops;
use crate::options::{FormValue, short, utf16_len};
use crate::pdf::{self, DEPTH, Frame, Pdf, lookup, text};
use crate::used::{self, Cache, Names, Unknown};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    CheckBox,
    Radio,
    Dropdown,
    List,
    Button,
    Signature,
}

const PASSWORD: i64 = 1 << 13;
const RICH_TEXT: i64 = 1 << 25;
const COMBO: i64 = 1 << 17;
const EDITABLE: i64 = 1 << 18;
const SORTED: i64 = 1 << 19;
const SEVERAL: i64 = 1 << 21;
const RADIO: i64 = 1 << 15;
const PUSH_BUTTON: i64 = 1 << 16;
/// Radio buttons with the same state go on and off together.
const UNISON: i64 = 1 << 25;

/// Annotation flags of a widget that nobody sees.
const HIDDEN: i64 = 1 << 1;
const NO_VIEW: i64 = 1 << 5;

#[derive(Clone, Debug)]
struct Field {
    id: ObjectId,
    kind: Kind,
    /// `None` when it cannot be read.
    name: Option<String>,
    /// Where it shows. A field with one place is often that place itself.
    widgets: Vec<ObjectId>,
}

/// The fields in the order of the form, without the groups they are in.
fn fields(pdf: &Pdf) -> Vec<Field> {
    let references = |items: &Object| -> Vec<ObjectId> {
        pdf.resolve(items)
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_reference().ok())
                    .filter(|id| pdf.dict(*id).is_some())
                    .collect()
            })
            .unwrap_or_default()
    };
    let Some(form) = pdf.form() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut open = form.get(b"Fields").map(references).unwrap_or_default();
    open.reverse();
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        let kids = pdf
            .dict(id)
            .and_then(|dict| dict.get(b"Kids").ok())
            .map(references);
        let is_group = kids
            .iter()
            .flatten()
            .any(|kid| pdf.dict(*kid).is_some_and(|kid| kid.has(b"T")));
        if is_group {
            open.extend(kids.into_iter().flatten().rev());
        } else if let Some(kind) = kind(pdf, id) {
            found.push(Field {
                id,
                kind,
                name: name(pdf, id),
                widgets: kids.unwrap_or_else(|| vec![id]),
            });
        }
    }
    found
}

fn kind(pdf: &Pdf, id: ObjectId) -> Option<Kind> {
    let flags = flags(pdf, id);
    match value_of(pdf, id, b"FT").as_name().ok()? {
        b"Tx" => Some(Kind::Text),
        b"Btn" if flags & PUSH_BUTTON != 0 => Some(Kind::Button),
        b"Btn" if flags & RADIO != 0 => Some(Kind::Radio),
        b"Btn" => Some(Kind::CheckBox),
        b"Ch" if flags & COMBO != 0 => Some(Kind::Dropdown),
        b"Ch" => Some(Kind::List),
        b"Sig" => Some(Kind::Signature),
        _ => None,
    }
}

/// An entry of a field or of a group it is in; null when there is none.
fn value_of<'a>(pdf: &'a Pdf, id: ObjectId, key: &[u8]) -> &'a Object {
    pdf.inherited(id, key)
        .map_or(&Object::Null, |value| pdf.resolve(value))
}

fn flags(pdf: &Pdf, id: ObjectId) -> i64 {
    value_of(pdf, id, b"Ff").as_i64().unwrap_or(0)
}

fn name(pdf: &Pdf, id: ObjectId) -> Option<String> {
    let mut parts = Vec::new();
    let mut at = Some(id);
    for _ in 0..DEPTH {
        let Some(id) = at else { break };
        let Some(dict) = pdf.dict(id) else { break };
        match lookup(&pdf.doc, dict, b"T") {
            Object::Null => {}
            part => parts.push(text(part)?),
        }
        at = dict.get(b"Parent").and_then(Object::as_reference).ok();
    }
    parts.reverse();
    Some(parts.join("."))
}

/// Names in a PDF are bytes, by custom in UTF-8.
fn name_text(name: &[u8]) -> String {
    String::from_utf8(name.to_vec())
        .unwrap_or_else(|_| name.iter().map(|byte| char::from(*byte)).collect())
}

/// The name of the look a button has when it is on.
pub fn on_state(pdf: &Pdf, widget: ObjectId) -> Option<Vec<u8>> {
    match normal_look(pdf, widget) {
        Object::Dictionary(states) => states
            .iter()
            .map(|(state, _)| state)
            .find(|state| *state != b"Off")
            .cloned(),
        _ => None,
    }
}

/// The look of a widget: a stream, or for a button one for each state.
fn normal_look(pdf: &Pdf, widget: ObjectId) -> &Object {
    match pdf.entry(widget, b"AP") {
        Object::Dictionary(looks) => lookup(&pdf.doc, looks, b"N"),
        _ => &Object::Null,
    }
}

/// The state a button field has.
fn state(pdf: &Pdf, field: &Field) -> Vec<u8> {
    pdf::state(value_of(pdf, field.id, b"V"))
        .unwrap_or(b"Off")
        .to_vec()
}

/// Whether buttons with the same state are different choices.
pub fn are_apart(pdf: &Pdf, field: ObjectId) -> bool {
    let flags = flags(pdf, field);
    flags & RADIO != 0 && flags & UNISON == 0
}

/// Which buttons of a field are on when it has this state. Several radio buttons can have the same
/// state and yet be different choices. Then the one that shows as chosen is the one.
pub fn lit(pdf: &Pdf, field: ObjectId, widgets: &[ObjectId], state: &[u8]) -> Result<Vec<usize>> {
    let same: Vec<usize> = widgets
        .iter()
        .enumerate()
        .filter(|(_, widget)| on_state(pdf, **widget).is_some_and(|on| on == state))
        .map(|(place, _)| place)
        .collect();
    if same.len() < 2 || !are_apart(pdf, field) {
        return Ok(same);
    }
    let shown: Vec<usize> = same
        .iter()
        .copied()
        .filter(|place| {
            pdf.entry(widgets[*place], b"AS")
                .as_name()
                .is_ok_and(|shown| shown == state)
        })
        .collect();
    if shown.len() == 1 {
        Ok(shown)
    } else {
        Err(Error::invalid(
            "Several buttons of a form field have the same name, and it is not clear which is chosen.",
        ))
    }
}

fn texts(pdf: &Pdf, object: &Object) -> Vec<String> {
    match object {
        Object::Array(items) => items
            .iter()
            .filter_map(|item| text(pdf.resolve(item)))
            .collect(),
        other => text(other).into_iter().collect(),
    }
}

/// Whether two values say the same. One text can be written in several ways, and one choice as a
/// list or by itself.
fn is_same(pdf: &Pdf, one: &Object, other: &Object) -> bool {
    one == other || (!one.is_null() && texts(pdf, one) == texts(pdf, other))
}

/// One of the things that a dropdown or a list offers.
struct Choice {
    /// What the form stores.
    stored: String,
    /// What people see.
    label: String,
}

fn choices(pdf: &Pdf, field: &Field) -> Vec<Choice> {
    let same = |label: String| Choice {
        stored: label.clone(),
        label,
    };
    let options = value_of(pdf, field.id, b"Opt");
    let Ok(options) = options.as_array() else {
        return text(options).into_iter().map(same).collect();
    };
    options
        .iter()
        .filter_map(|option| match pdf.resolve(option) {
            Object::Array(pair) => {
                let stored = text(pdf.resolve(pair.first()?))?;
                match pair.get(1).and_then(|label| text(pdf.resolve(label))) {
                    Some(label) => Some(Choice { stored, label }),
                    None => Some(same(stored)),
                }
            }
            other => text(other).map(same),
        })
        .collect()
}

fn labels(choices: Vec<Choice>) -> Vec<String> {
    choices.into_iter().map(|choice| choice.label).collect()
}

/// What people mean by a text: a label, or else what the form stores for one.
fn find_choice(choices: &[Choice], text: &str) -> Option<usize> {
    choices
        .iter()
        .position(|choice| choice.label == text)
        .or_else(|| choices.iter().position(|choice| choice.stored == text))
}

/// What is chosen: the places in the list, and texts that are not in it.
fn chosen(pdf: &Pdf, field: &Field, choices: &[Choice]) -> Vec<std::result::Result<usize, String>> {
    // Two labels can stand for one stored value. Then the places say which it is, where they do
    // not contradict the value.
    let listed = places(pdf, field).unwrap_or_default();
    let mut free: HashMap<&str, VecDeque<usize>> = HashMap::new();
    let mut is_free = HashSet::new();
    for place in listed.into_iter().chain(0..choices.len()) {
        if let Some(choice) = choices.get(place)
            && is_free.insert(place)
        {
            free.entry(&choice.stored).or_default().push_back(place);
        }
    }
    texts(pdf, value_of(pdf, field.id, b"V"))
        .into_iter()
        .map(|value| {
            free.get_mut(value.as_str())
                .and_then(VecDeque::pop_front)
                .ok_or(value)
        })
        .collect()
}

/// The places of what is chosen, as the field gives them.
fn places(pdf: &Pdf, field: &Field) -> Option<Vec<usize>> {
    let places = value_of(pdf, field.id, b"I").as_array().ok()?;
    Some(
        places
            .iter()
            .filter_map(|place| usize::try_from(pdf.resolve(place).as_i64().ok()?).ok())
            .collect(),
    )
}

/// The same as people see it.
fn chosen_labels(pdf: &Pdf, field: &Field) -> Vec<String> {
    let choices = choices(pdf, field);
    chosen(pdf, field, &choices)
        .into_iter()
        .map(|choice| match choice {
            Ok(place) => choices[place].label.clone(),
            Err(text) => text,
        })
        .collect()
}

/// The buttons of a radio group: the place and the state of each, and the name of the choice.
fn radio_choices(pdf: &Pdf, field: &Field) -> Vec<(usize, Vec<u8>, String)> {
    let names = match value_of(pdf, field.id, b"Opt") {
        Object::Null => Vec::new(),
        options => texts(pdf, options),
    };
    field
        .widgets
        .iter()
        .enumerate()
        .filter_map(|(index, widget)| {
            let state = on_state(pdf, *widget)?;
            // The names are in the order of the buttons, also of those without a look.
            let name = names
                .get(index)
                .cloned()
                .unwrap_or_else(|| name_text(&state));
            Some((index, state, name))
        })
        .collect()
}

/// A field as the API lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    pub value: FieldValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldType {
    Text,
    #[serde(rename = "checkbox")]
    CheckBox,
    RadioGroup,
    Dropdown,
    OptionList,
    Button,
    Signature,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FieldValue {
    Ticked(bool),
    Text(String),
    Chosen(Vec<String>),
    None,
}

impl From<Option<String>> for FieldValue {
    fn from(text: Option<String>) -> Self {
        text.map_or(Self::None, Self::Text)
    }
}

/// Every field with its type, value and choices.
pub fn extract(file: &[u8]) -> Result<Vec<FieldInfo>> {
    let pdf = Pdf::load(file)?;
    fields(&pdf)
        .iter()
        .map(|field| {
            let Some(name) = field.name.clone() else {
                return Err(Error::invalid("The name of a form field cannot be read."));
            };
            let (kind, value, options) = match field.kind {
                // Nobody should read a password out of a file.
                Kind::Text if flags(&pdf, field.id) & PASSWORD != 0 => {
                    (FieldType::Text, FieldValue::None, None)
                }
                Kind::Text => {
                    let value = text(value_of(&pdf, field.id, b"V"));
                    (FieldType::Text, value.into(), None)
                }
                Kind::CheckBox => {
                    let first = field.widgets.first();
                    let on = first.and_then(|first| on_state(&pdf, *first));
                    let ticked = on.is_some_and(|on| on == state(&pdf, field));
                    (FieldType::CheckBox, FieldValue::Ticked(ticked), None)
                }
                Kind::Radio => {
                    let choices = radio_choices(&pdf, field);
                    let state = state(&pdf, field);
                    let lit = lit(&pdf, field.id, &field.widgets, &state)?;
                    let value = (state != b"Off").then(|| {
                        choices
                            .iter()
                            .find(|(place, ..)| lit.contains(place))
                            .map_or_else(|| name_text(&state), |(.., name)| name.clone())
                    });
                    let names = choices.into_iter().map(|(.., name)| name).collect();
                    (FieldType::RadioGroup, value.into(), Some(names))
                }
                Kind::Dropdown => (
                    FieldType::Dropdown,
                    chosen_labels(&pdf, field).into_iter().next().into(),
                    Some(labels(choices(&pdf, field))),
                ),
                Kind::List => (
                    FieldType::OptionList,
                    FieldValue::Chosen(chosen_labels(&pdf, field)),
                    Some(labels(choices(&pdf, field))),
                ),
                Kind::Button => (FieldType::Button, FieldValue::None, None),
                Kind::Signature => (FieldType::Signature, FieldValue::None, None),
            };
            Ok(FieldInfo {
                name,
                kind,
                value,
                options,
            })
        })
        .collect()
}

pub fn fill(
    file: &[u8],
    values: Vec<(String, FormValue)>,
    flatten: bool,
    fonts: &mut FontFiles,
) -> Result<Output> {
    let mut pdf = Pdf::load(file)?;
    forget_xfa(&mut pdf);
    let fields = fields(&pdf);
    settle_values(&mut pdf, &fields);
    let looks = looks(&pdf, &fields);
    // A field with an unreadable name hides itself and those after it. Of two with one name, the
    // first is filled.
    let mut by_name: HashMap<&str, &Field> = HashMap::new();
    for field in &fields {
        let Some(name) = &field.name else { break };
        by_name.entry(name).or_insert(field);
    }

    let mut changed = HashSet::new();
    let mut filled = Vec::new();
    let mut missing = Vec::new();
    for (name, value) in values {
        let done = match by_name.get(name.as_str()) {
            Some(field) => {
                let before = value_of(&pdf, field.id, b"V").clone();
                let done = set(&mut pdf, field, value)?;
                // To reset the form would bring the old value back.
                let is_button = matches!(field.kind, Kind::CheckBox | Kind::Radio);
                if !before.is_null()
                    && !is_button
                    && !is_same(&pdf, value_of(&pdf, field.id, b"V"), &before)
                    && is_same(&pdf, value_of(&pdf, field.id, b"DV"), &before)
                {
                    pdf.dict_mut(field.id).remove(b"DV");
                }
                done
            }
            None => false,
        };
        if done {
            changed.insert(by_name[name.as_str()].id);
            filled.push(name);
        } else {
            missing.push(name);
        }
    }
    drop(by_name);

    draw(&mut pdf, &fields, &changed, flatten, fonts)?;
    let current = if flatten {
        flatten_fields(&mut pdf, &fields)
    } else {
        self::looks(&pdf, &fields)
    };
    forget_looks(&mut pdf, looks.difference(&current).copied().collect())?;
    Ok(Output::Filled {
        pdf: pdf.save()?,
        filled,
        missing,
    })
}

pub fn flatten(file: &[u8], fonts: &mut FontFiles) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    forget_xfa(&mut pdf);
    let fields = fields(&pdf);
    settle_values(&mut pdf, &fields);
    let looks = looks(&pdf, &fields);
    draw(&mut pdf, &fields, &HashSet::new(), true, fonts)?;
    let current = flatten_fields(&mut pdf, &fields);
    forget_looks(&mut pdf, looks.difference(&current).copied().collect())?;
    pdf.save()
}

/// A value can stand on a group, for all fields in it, or again on a widget. Gives each field its
/// own, so that none stays where a new one does not replace it.
fn settle_values(pdf: &mut Pdf, fields: &[Field]) {
    let mut own = Vec::new();
    let mut others = HashSet::new();
    for field in fields {
        for key in ["V", "DV"] {
            let has_own = !pdf.entry(field.id, key.as_bytes()).is_null();
            if let (false, Some(value)) = (has_own, pdf.inherited(field.id, key.as_bytes())) {
                own.push((field.id, key, value.clone()));
            }
        }
        others.extend(field.widgets.iter().filter(|widget| **widget != field.id));
        let above = |id: ObjectId| pdf.dict(id)?.get(b"Parent").ok()?.as_reference().ok();
        let mut at = above(field.id);
        while let Some(id) = at
            && pdf.dict(id).is_some()
            && others.insert(id)
        {
            at = above(id);
        }
    }
    for (id, key, value) in own {
        pdf.dict_mut(id).set(key, value);
    }
    for id in others {
        for key in [b"V" as &[u8], b"DV", b"RV"] {
            pdf.dict_mut(id).remove(key);
        }
    }
}

/// The looks of all fields, for each state and each use.
fn looks(pdf: &Pdf, fields: &[Field]) -> HashSet<ObjectId> {
    let mut found = HashSet::new();
    for widget in fields.iter().flat_map(|field| &field.widgets) {
        let Ok(looks) = pdf.entry(*widget, b"AP").as_dict() else {
            continue;
        };
        for (_, look) in looks {
            found.extend(look.as_reference());
            if let Object::Dictionary(states) = pdf.resolve(look) {
                found.extend(
                    states
                        .iter()
                        .filter_map(|(_, look)| look.as_reference().ok()),
                );
            }
        }
    }
    found
}

/// Takes looks that no field has any more out of lists of resources, when nothing draws them. They
/// would keep earlier and hidden values in the file.
#[allow(clippy::needless_pass_by_value)] // it is made for this
fn forget_looks(pdf: &mut Pdf, old: HashSet<ObjectId>) -> Result<()> {
    if old.is_empty() {
        return Ok(());
    }
    let old_names = |pdf: &Pdf, resources: &Dictionary| -> Vec<Vec<u8>> {
        lookup(&pdf.doc, resources, b"XObject")
            .as_dict()
            .into_iter()
            .flatten()
            .filter(|(_, value)| value.as_reference().is_ok_and(|id| old.contains(&id)))
            .map(|(name, _)| name.clone())
            .collect()
    };
    let mut cache = Cache::default();
    let mut changes = Vec::new();
    let pages: HashSet<ObjectId> = pdf.pages.iter().copied().collect();
    let drawings = pdf
        .doc
        .objects
        .iter()
        .filter_map(|(id, object)| match object {
            Object::Stream(stream) if stream.dict.has(b"Resources") => Some(*id),
            // The nodes of the tree of pages, from which pages have copies by then.
            Object::Dictionary(dict) if dict.has(b"Kids") && dict.has(b"Resources") => Some(*id),
            _ => None,
        });
    for id in pages.iter().copied().chain(drawings) {
        let Some(Ok(resources)) = pdf
            .inherited(id, b"Resources")
            .map(|resources| pdf.resolve(resources).as_dict())
        else {
            continue;
        };
        let names = old_names(pdf, resources);
        if names.is_empty() {
            continue;
        }
        let mut read = || {
            let mut used = Names::default();
            match pdf.doc.objects.get(&id) {
                Some(Object::Stream(stream)) => {
                    used.read(&pdf::unpack(&pdf.doc, stream).ok_or(Unknown)?)?;
                }
                Some(Object::Dictionary(page)) if pages.contains(&id) => {
                    used.read(&used::page_content(&pdf.doc, page)?)?;
                }
                _ => {}
            }
            used::trim_resources(&pdf.doc, resources, used, &mut cache)
        };
        let used = read().map_err(|Unknown| {
            Error::invalid(
                "The PDF has a drawing that cannot be read, so it is not certain that no earlier value would stay.",
            )
        })?;
        let used = used.get(b"XObject").and_then(Object::as_dict).ok();
        let mut group = lookup(&pdf.doc, resources, b"XObject")
            .as_dict()
            .cloned()
            .unwrap_or_default();
        for name in names {
            if !used.is_some_and(|used| used.has(&name)) {
                group.remove(&name);
            }
        }
        let mut resources = resources.clone();
        resources.set("XObject", group);
        changes.push((id, resources));
    }
    for (id, resources) in changes {
        pdf.dict_mut(id).set("Resources", resources);
    }
    let shared = pdf
        .form()
        .and_then(|form| lookup(&pdf.doc, form, b"DR").as_dict().ok());
    if let Some(mut shared) = shared.cloned() {
        let names = old_names(pdf, &shared);
        if !names.is_empty() {
            let group = lookup(&pdf.doc, &shared, b"XObject").as_dict().cloned();
            let mut group = group.unwrap_or_default();
            for name in names {
                group.remove(&name);
            }
            shared.set("XObject", group);
            pdf.form_mut().set("DR", shared);
        }
    }
    Ok(())
}

/// Sets the value of a field, when it is of the right kind for it.
fn set(pdf: &mut Pdf, field: &Field, value: FormValue) -> Result<bool> {
    match (field.kind, value) {
        (Kind::Text, FormValue::Text(value)) => {
            if flags(pdf, field.id) & PASSWORD != 0 {
                return Err(refused(
                    field,
                    "it is for a password, which a PDF must not store",
                ));
            }
            if let Ok(most) = value_of(pdf, field.id, b"MaxLen").as_i64()
                && utf16_len(&value) as i64 > most
            {
                return Err(refused(
                    field,
                    &format!("the text is longer than the {most} characters it takes"),
                ));
            }
            let flags = flags(pdf, field.id);
            let dict = pdf.dict_mut(field.id);
            // The same text with markup, which would not match any more.
            dict.remove(b"RV");
            if flags & RICH_TEXT != 0 {
                dict.set("Ff", flags & !RICH_TEXT);
            }
            if value.is_empty() {
                clear(pdf, field.id);
            } else {
                dict.set("V", lopdf::text_string(&value));
            }
        }
        (Kind::CheckBox, FormValue::Ticked(ticked)) => {
            let on = field
                .widgets
                .first()
                .and_then(|first| on_state(pdf, *first))
                .unwrap_or_else(|| b"Yes".to_vec());
            set_state(pdf, field, if ticked { on } else { b"Off".to_vec() }, None);
        }
        (Kind::Radio, FormValue::Text(choice)) => {
            let choices = radio_choices(pdf, field);
            let Some((place, state, _)) = choices.iter().rfind(|(.., name)| *name == choice) else {
                return Err(refused(field, NOT_OFFERED));
            };
            let is_alone = flags(pdf, field.id) & UNISON == 0;
            set_state(pdf, field, state.clone(), is_alone.then_some(*place));
        }
        (Kind::Dropdown, FormValue::Text(value)) => {
            let choices = choices(pdf, field);
            let place = find_choice(&choices, &value);
            if place.is_none() {
                let flags = flags(pdf, field.id);
                pdf.dict_mut(field.id).set("Ff", flags | EDITABLE);
            }
            let stored = place.map_or(&value, |place| &choices[place].stored);
            let same = choices.iter().filter(|choice| choice.stored == *stored);
            let is_unclear = same.count() > 1;
            let dict = pdf.dict_mut(field.id);
            dict.set("V", lopdf::text_string(stored));
            dict.remove(b"I");
            if let (true, Some(place)) = (is_unclear, place) {
                dict.set("I", vec![Object::Integer(place as i64)]);
            }
        }
        (Kind::List, FormValue::Chosen(values)) => {
            let choices = choices(pdf, field);
            let mut places = Vec::new();
            for value in &values {
                match find_choice(&choices, value) {
                    Some(place) => places.push(place),
                    None => return Err(refused(field, NOT_OFFERED)),
                }
            }
            // In the order they were given, each once.
            let mut seen = HashSet::new();
            places.retain(|place| seen.insert(*place));
            let mut stored: Vec<Object> = places
                .iter()
                .map(|place| lopdf::text_string(&choices[*place].stored))
                .collect();
            places.sort_unstable();
            let flags = flags(pdf, field.id);
            let dict = pdf.dict_mut(field.id);
            dict.remove(b"I");
            if !places.is_empty() {
                let places: Vec<Object> = places
                    .into_iter()
                    .map(|place| Object::Integer(place as i64))
                    .collect();
                dict.set("I", places);
            }
            if stored.len() > 1 {
                dict.set("Ff", flags | SEVERAL);
                dict.set("V", stored);
            } else if let Some(value) = stored.pop() {
                dict.set("V", value);
            } else {
                clear(pdf, field.id);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Removes a value. When a group above has one too, an empty text stands before it.
fn clear(pdf: &mut Pdf, field: ObjectId) {
    pdf.dict_mut(field).remove(b"V");
    if pdf.inherited(field, b"V").is_some() {
        pdf.dict_mut(field).set("V", lopdf::text_string(""));
    }
}

const NOT_OFFERED: &str = "the value is not one of its choices";

/// Names the field and the reason, but not the value or what is in the form: errors end up in
/// logs.
fn refused(field: &Field, reason: &str) -> Error {
    let name = field.name.as_deref().unwrap_or_default();
    Error::bad(format!("fields.{}: {reason}", short(name)))
}

/// Turns the buttons with a state on and the others off, or only `one` of them on.
fn set_state(pdf: &mut Pdf, field: &Field, state: Vec<u8>, one: Option<usize>) {
    for (place, widget) in field.widgets.iter().enumerate() {
        let on = on_state(pdf, *widget);
        // One that has no look yet gets the look of this state.
        let is_on = on.is_none_or(|on| on == state) && one.is_none_or(|one| one == place);
        let shown = if is_on {
            state.clone()
        } else {
            b"Off".to_vec()
        };
        pdf.dict_mut(*widget).set("AS", Object::Name(shown));
    }
    pdf.dict_mut(field.id).set("V", Object::Name(state));
}

/// Makes the fields that were `changed` show what they hold, and every one that has no look yet.
/// Before a form is flattened, all others are looked at, too: a look stays when it surely shows the
/// value. Otherwise it is made anew, unless that would lose more than text.
fn draw(
    pdf: &mut Pdf,
    fields: &[Field],
    changed: &HashSet<ObjectId>,
    flatten: bool,
    fonts: &mut FontFiles,
) -> Result<()> {
    // The form itself says that its looks are not made yet, or outdated.
    let is_outdated = matches!(form_default(pdf, b"NeedAppearances"), Object::Boolean(true));
    let mut artist = Artist::new(Pen::new(fonts, false));
    for field in fields {
        let is_button = matches!(field.kind, Kind::CheckBox | Kind::Radio);
        if field.kind == Kind::Text && flags(pdf, field.id) & PASSWORD != 0 {
            for key in [b"V" as &[u8], b"DV", b"RV"] {
                pdf.dict_mut(field.id).remove(key);
            }
            // It can show the password, also where nobody sees it.
            for widget in &field.widgets {
                pdf.dict_mut(*widget).remove(b"AP");
            }
        }
        let is_changed = changed.contains(&field.id);
        let missing = |widget: &ObjectId| match (field.kind, normal_look(pdf, *widget)) {
            (Kind::Signature, _) => false,
            (Kind::CheckBox | Kind::Radio, Object::Dictionary(states)) => {
                let state = pdf.entry(*widget, b"AS").as_name();
                // A button that is off needs no look for that.
                state.is_ok_and(|state| state != b"Off" && !states.has(state))
            }
            (Kind::CheckBox | Kind::Radio, _) => true,
            (_, look) => look.as_stream().is_err(),
        };
        let wrong = |widget: &ObjectId| match field.kind {
            _ if !flatten => false,
            Kind::Text | Kind::Dropdown => is_outdated || !shown::shows(pdf, field, *widget),
            // It cannot be told from its look what a list marks as chosen.
            Kind::List => true,
            _ => false,
        };
        // What nobody sees is not drawn, unless it gets a new value that its look would lack.
        let widgets: Vec<ObjectId> = field
            .widgets
            .iter()
            .copied()
            .filter(|widget| !is_hidden(pdf, *widget) || (is_changed && !flatten))
            .collect();
        if (is_changed && !is_button)
            || widgets
                .iter()
                .any(|widget| missing(widget) || wrong(widget))
        {
            if flatten
                && !is_changed
                && field.kind != Kind::Button
                && widgets
                    .iter()
                    .any(|widget| shown::has_artwork(pdf, *widget))
            {
                let name = short(field.name.as_deref().unwrap_or_default());
                return Err(Error::invalid(format!(
                    "The form field {name}: it is not certain that its look shows its value, and a new one would lose the drawing in it."
                )));
            }
            for widget in &widgets {
                let drawn = if field.kind == Kind::Text
                    && value_of(pdf, field.id, b"V").as_stream().is_ok()
                {
                    Err(Error::invalid(""))
                } else {
                    artist.draw(pdf, field, *widget)
                };
                match drawn {
                    Err(Error::BadRequest(_)) if is_changed => {
                        return Err(refused(field, CANNOT_SHOW));
                    }
                    Err(Error::BadRequest(_) | Error::InvalidPdf(_)) if flatten => {
                        let name = short(field.name.as_deref().unwrap_or_default());
                        return Err(Error::invalid(format!(
                            "The form field {name}: {CANNOT_SHOW}"
                        )));
                    }
                    // Not asked for, it stays a field, so it can keep its look.
                    Ok(()) | Err(Error::BadRequest(_) | Error::InvalidPdf(_)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        if is_button && (is_changed || flatten) {
            show_state(pdf, field)?;
        }
    }
    artist.finish(&mut pdf.doc)
}

const CANNOT_SHOW: &str =
    "its value cannot be shown: it is too long for its place, or there is no font for a character";

/// Makes the buttons of a field show its value, which is what counts.
fn show_state(pdf: &mut Pdf, field: &Field) -> Result<()> {
    let state = state(pdf, field);
    let lit = lit(pdf, field.id, &field.widgets, &state)?;
    if state != b"Off" && lit.is_empty() && !field.widgets.is_empty() {
        return Err(Error::invalid(
            "The value of a form field does not belong to any of its buttons.",
        ));
    }
    for (place, widget) in field.widgets.iter().enumerate() {
        let shown = if lit.contains(&place) {
            state.clone()
        } else {
            b"Off".to_vec()
        };
        pdf.dict_mut(*widget).set("AS", Object::Name(shown));
    }
    Ok(())
}

fn is_hidden(pdf: &Pdf, widget: ObjectId) -> bool {
    pdf.entry(widget, b"F").as_i64().unwrap_or(0) & (HIDDEN | NO_VIEW) != 0
}

/// Makes what fields show part of their pages, and removes the form. Returns the looks it drew.
fn flatten_fields(pdf: &mut Pdf, fields: &[Field]) -> HashSet<ObjectId> {
    let frame = Frame::new(&mut pdf.doc);
    let mut page_of: HashMap<ObjectId, ObjectId> = HashMap::new();
    for page in &pdf.pages {
        for annotation in pdf.annotations(*page) {
            page_of.entry(annotation).or_insert(*page);
        }
    }
    let mut drawn: HashMap<ObjectId, Vec<(ObjectId, [f64; 6])>> = HashMap::new();
    let mut gone = HashSet::new();
    for field in fields {
        gone.insert(field.id);
        for widget in &field.widgets {
            gone.insert(*widget);
            let page = page_of.get(widget).copied().or_else(|| {
                let page = pdf.dict(*widget)?.get(b"P").ok()?.as_reference().ok()?;
                pdf.pages.contains(&page).then_some(page)
            });
            if let Some(page) = page
                && let Some(look) = shown_look(pdf, *widget)
            {
                drawn.entry(page).or_default().push(look);
            }
        }
    }

    let current = drawn.values().flatten().map(|(look, _)| *look).collect();
    let pages: HashSet<ObjectId> = pdf.pages.iter().copied().collect();
    for page in pages {
        if let Some(looks) = drawn.remove(&page) {
            let entries = looks
                .iter()
                .map(|(look, _)| ("XObject", "Field", Object::Reference(*look)))
                .collect();
            let names = pdf.add_resources(page, entries);
            let mut ops = Ops::new();
            for ((_, matrix), name) in looks.iter().zip(names) {
                ops.save()
                    .matrix(*matrix)
                    .raw(&format!("/{name} Do"))
                    .restore();
            }
            let drawing = pdf
                .doc
                .add_object(lopdf::Stream::new(Dictionary::new(), ops.into_bytes()));
            pdf.surround(page, &frame, None, Some(drawing));
        }
        if let Ok(annotations) = pdf.entry(page, b"Annots").as_array() {
            let rest: Vec<Object> = annotations
                .iter()
                .filter(|item| item.as_reference().map_or(true, |id| !gone.contains(&id)))
                .cloned()
                .collect();
            if rest.is_empty() {
                pdf.dict_mut(page).remove(b"Annots");
            } else {
                pdf.dict_mut(page).set("Annots", rest);
            }
        }
    }
    for id in gone {
        pdf.doc.objects.remove(&id);
    }
    if let Ok(catalog) = pdf.doc.catalog_mut() {
        catalog.remove(b"AcroForm");
    }
    current
}

/// What a widget shows now, and the matrix that puts it in its place on the page.
fn shown_look(pdf: &Pdf, widget: ObjectId) -> Option<(ObjectId, [f64; 6])> {
    if is_hidden(pdf, widget) {
        return None;
    }
    let looks = pdf.entry(widget, b"AP").as_dict().ok()?;
    let mut look = looks.get(b"N").ok()?;
    if let Object::Dictionary(states) = pdf.resolve(look) {
        // It was set to the value of the field before.
        let shown = pdf.entry(widget, b"AS").as_name().unwrap_or(b"Off");
        look = states.get(shown).ok()?;
    }
    let id = look.as_reference().ok()?;
    let stream = pdf.doc.get_object(id).ok()?.as_stream().ok()?;

    // As PDF says: the box of the look, turned by its matrix, fills the rectangle of the widget.
    let list = |key: &[u8]| -> Vec<f64> {
        lookup(&pdf.doc, &stream.dict, key)
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| pdf.resolve(item).as_float_f64().ok())
                    .collect()
            })
            .unwrap_or_default()
    };
    let place = pdf.rect(widget, b"Rect")?;
    let [x1, y1, x2, y2] = list(b"BBox")[..] else {
        return None;
    };
    let [a, b, c, d, e, f] = list(b"Matrix")[..]
        .try_into()
        .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let corners = [(x1, y1), (x1, y2), (x2, y1), (x2, y2)]
        .map(|(x, y)| (a * x + c * y + e, b * x + d * y + f));
    let least = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::MAX, f64::min);
    let most = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::MIN, f64::max);
    let (left, bottom) = (least(|corner| corner.0), least(|corner| corner.1));
    let (width, height) = (
        most(|corner| corner.0) - left,
        most(|corner| corner.1) - bottom,
    );
    let ratio = |place: f64, look: f64| {
        let ratio = place / look;
        // Rounding in the file is no reason to blur the look.
        if look.abs() < 1e-6 || (ratio - 1.0).abs() < 0.005 {
            1.0
        } else {
            ratio
        }
    };
    let (sx, sy) = (ratio(place.width, width), ratio(place.height, height));
    Some((
        id,
        [sx, 0.0, 0.0, sy, place.x - left * sx, place.y - bottom * sy],
    ))
}

/// Whether a list shows its choices by the alphabet.
fn is_sorted(pdf: &Pdf, field: &Field) -> bool {
    flags(pdf, field.id) & SORTED != 0
}

/// The defaults of the form as a whole, which fields fall back to.
fn form_default<'a>(pdf: &'a Pdf, key: &[u8]) -> &'a Object {
    pdf.form()
        .map_or(&Object::Null, |form| lookup(&pdf.doc, form, key))
}

/// Forms can have a second description, which readers would show instead. It holds values, too.
fn forget_xfa(pdf: &mut Pdf) {
    if pdf.form().is_some() {
        pdf.form_mut().remove(b"XFA");
    }
}
