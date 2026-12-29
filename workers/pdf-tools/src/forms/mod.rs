//! Interactive forms: list the fields, fill them, and turn them into plain page content.

mod appearance;
mod layout;

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId};
use serde::{Deserialize, Serialize};

use self::appearance::Artist;
use crate::error::{Error, Result};
use crate::fonts::{FontFiles, Pen};
use crate::operations::Output;
use crate::ops::Ops;
use crate::options::{FormValue, utf16_len};
use crate::pdf::{self, DEPTH, Frame, Pdf, lookup, text};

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

const RICH_TEXT: i64 = 1 << 25;
const COMBO: i64 = 1 << 17;
const EDITABLE: i64 = 1 << 18;
const SORTED: i64 = 1 << 19;
const SEVERAL: i64 = 1 << 21;
const RADIO: i64 = 1 << 15;
const PUSH_BUTTON: i64 = 1 << 16;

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
    let Some(form) = form(pdf) else {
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

fn form(pdf: &Pdf) -> Option<&Dictionary> {
    lookup(&pdf.doc, pdf.doc.catalog().ok()?, b"AcroForm")
        .as_dict()
        .ok()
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
fn on_state(pdf: &Pdf, widget: ObjectId) -> Option<Vec<u8>> {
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

fn state(pdf: &Pdf, field: &Field) -> Vec<u8> {
    value_of(pdf, field.id, b"V")
        .as_name()
        .unwrap_or(b"Off")
        .to_vec()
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

/// What a dropdown or a list offers, as people see it.
fn choices(pdf: &Pdf, field: &Field) -> Vec<String> {
    let options = value_of(pdf, field.id, b"Opt");
    let Ok(options) = options.as_array() else {
        return text(options).into_iter().collect();
    };
    options
        .iter()
        .filter_map(|option| match pdf.resolve(option) {
            Object::Array(pair) => {
                let shown = pair.get(1).and_then(|shown| text(pdf.resolve(shown)));
                shown.or_else(|| text(pdf.resolve(pair.first()?)))
            }
            other => text(other),
        })
        .collect()
}

fn chosen(pdf: &Pdf, field: &Field) -> Vec<String> {
    texts(pdf, value_of(pdf, field.id, b"V"))
}

/// The buttons of a radio group: the state each stands for, and the name of the choice.
fn radio_choices(pdf: &Pdf, field: &Field) -> Vec<(Vec<u8>, String)> {
    let states: Vec<Vec<u8>> = field
        .widgets
        .iter()
        .filter_map(|widget| on_state(pdf, *widget))
        .collect();
    let names = match value_of(pdf, field.id, b"Opt") {
        Object::Null => Vec::new(),
        options => texts(pdf, options),
    };
    states
        .into_iter()
        .enumerate()
        .map(|(index, state)| {
            let name = names
                .get(index)
                .cloned()
                .unwrap_or_else(|| name_text(&state));
            (state, name)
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
                    let value = (state != b"Off").then(|| {
                        choices
                            .iter()
                            .find(|(choice, _)| *choice == state)
                            .map_or_else(|| name_text(&state), |(_, name)| name.clone())
                    });
                    let names = choices.into_iter().map(|(_, name)| name).collect();
                    (FieldType::RadioGroup, value.into(), Some(names))
                }
                Kind::Dropdown => (
                    FieldType::Dropdown,
                    chosen(&pdf, field).into_iter().next().into(),
                    Some(choices(&pdf, field)),
                ),
                Kind::List => (
                    FieldType::OptionList,
                    FieldValue::Chosen(chosen(&pdf, field)),
                    Some(choices(&pdf, field)),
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
            Some(field) => set(&mut pdf, field, value)?,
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

    draw(&mut pdf, &fields, &changed, fonts)?;
    if flatten {
        flatten_fields(&mut pdf, &fields);
    }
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
    draw(&mut pdf, &fields, &HashSet::new(), fonts)?;
    flatten_fields(&mut pdf, &fields);
    pdf.save()
}

/// Sets the value of a field, when it is of the right kind for it.
fn set(pdf: &mut Pdf, field: &Field, value: FormValue) -> Result<bool> {
    match (field.kind, value) {
        (Kind::Text, FormValue::Text(value)) => {
            if let Ok(most) = value_of(pdf, field.id, b"MaxLen").as_i64()
                && utf16_len(&value) as i64 > most
            {
                return Err(Error::bad(format!(
                    "fields.{}: the text has {} characters; the field takes {most}.",
                    field.name.as_deref().unwrap_or_default(),
                    utf16_len(&value)
                )));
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
            set_state(pdf, field, if ticked { on } else { b"Off".to_vec() });
        }
        (Kind::Radio, FormValue::Text(choice)) => {
            let choices = radio_choices(pdf, field);
            let Some((state, _)) = choices.iter().rfind(|(_, name)| *name == choice) else {
                let names: Vec<&str> = choices.iter().map(|(_, name)| name.as_str()).collect();
                return Err(not_offered(field, &choice, &names));
            };
            set_state(pdf, field, state.clone());
        }
        (Kind::Dropdown, FormValue::Text(choice)) => {
            if !choices(pdf, field).contains(&choice) {
                let flags = flags(pdf, field.id);
                pdf.dict_mut(field.id).set("Ff", flags | EDITABLE);
            }
            let dict = pdf.dict_mut(field.id);
            dict.set("V", lopdf::text_string(&choice));
            dict.remove(b"I");
        }
        (Kind::List, FormValue::Chosen(values)) => {
            let choices = choices(pdf, field);
            let mut places = Vec::new();
            for value in &values {
                let Some(place) = choices.iter().position(|choice| choice == value) else {
                    let names: Vec<&str> = choices.iter().map(String::as_str).collect();
                    return Err(not_offered(field, value, &names));
                };
                places.push(place as i64);
            }
            places.sort_unstable();
            let flags = flags(pdf, field.id);
            let dict = pdf.dict_mut(field.id);
            let values: Vec<Object> = values
                .iter()
                .map(|value| lopdf::text_string(value))
                .collect();
            if values.len() > 1 {
                dict.set("Ff", flags | SEVERAL);
                dict.set("V", values);
                dict.set(
                    "I",
                    places.into_iter().map(Object::Integer).collect::<Vec<_>>(),
                );
            } else {
                dict.remove(b"I");
                match values.into_iter().next() {
                    Some(value) => dict.set("V", value),
                    None => clear(pdf, field.id),
                }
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

fn not_offered(field: &Field, value: &str, choices: &[&str]) -> Error {
    Error::bad(format!(
        "fields.{}: \"{value}\" is not one of the choices: {}",
        field.name.as_deref().unwrap_or_default(),
        choices.join(", ")
    ))
}

fn set_state(pdf: &mut Pdf, field: &Field, state: Vec<u8>) {
    for widget in &field.widgets {
        let on = on_state(pdf, *widget);
        // One that has no look yet gets the look of this state.
        let is_on = on.is_none_or(|on| on == state);
        let shown = if is_on {
            state.clone()
        } else {
            b"Off".to_vec()
        };
        pdf.dict_mut(*widget).set("AS", Object::Name(shown));
    }
    pdf.dict_mut(field.id).set("V", Object::Name(state));
}

/// Draws the fields that were filled and those that arrive without a look.
fn draw(
    pdf: &mut Pdf,
    fields: &[Field],
    changed: &HashSet<ObjectId>,
    fonts: &mut FontFiles,
) -> Result<()> {
    let mut artist = Artist::new(Pen::new(fonts, false));
    for field in fields {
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
        let is_button = matches!(field.kind, Kind::CheckBox | Kind::Radio);
        let changed = changed.contains(&field.id) && !is_button;
        if changed || field.widgets.iter().any(missing) {
            for widget in &field.widgets {
                artist.draw(pdf, field, *widget)?;
            }
        }
    }
    artist.finish(&mut pdf.doc)
}

/// Makes what fields show part of their pages, and removes the form.
fn flatten_fields(pdf: &mut Pdf, fields: &[Field]) {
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
                && let Some(look) = shown_look(pdf, field, *widget)
            {
                drawn.entry(page).or_default().push(look);
            }
        }
    }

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
}

/// What a widget shows now, and the matrix that puts it in its place on the page.
fn shown_look(pdf: &Pdf, field: &Field, widget: ObjectId) -> Option<(ObjectId, [f64; 6])> {
    let flags = pdf.entry(widget, b"F").as_i64().unwrap_or(0);
    if flags & (HIDDEN | NO_VIEW) != 0 {
        return None;
    }
    let looks = pdf.entry(widget, b"AP").as_dict().ok()?;
    let mut look = looks.get(b"N").ok()?;
    if let Object::Dictionary(states) = pdf.resolve(look) {
        let shown = pdf.entry(widget, b"AS").as_name().ok();
        let value = state(pdf, field);
        look = [shown, Some(&value[..]), Some(b"Off")]
            .into_iter()
            .flatten()
            .find_map(|state| states.get(state).ok())?;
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
    form(pdf).map_or(&Object::Null, |form| pdf::lookup(&pdf.doc, form, key))
}

/// Forms made with an older tool can have a second description, which readers would show instead.
fn forget_xfa(pdf: &mut Pdf) {
    let Some(id) = pdf
        .doc
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"AcroForm").ok())
        .map(|form| form.as_reference().ok())
    else {
        return;
    };
    match id {
        Some(id) => {
            pdf.dict_mut(id).remove(b"XFA");
        }
        None => {
            if let Ok(Object::Dictionary(form)) = pdf
                .doc
                .catalog_mut()
                .and_then(|catalog| catalog.get_mut(b"AcroForm"))
            {
                form.remove(b"XFA");
            }
        }
    }
}
