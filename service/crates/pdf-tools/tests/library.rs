//! The operations as a Rust program uses them: typed options and bytes in, a typed result out.

use std::path::Path;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use pdf_tools::error::Error;
use pdf_tools::operations::{Operation, Output, Tools, run};
use pdf_tools::options::{Fill, FormValue, PageRange, Rotate};
use pdf_tools::{FieldType, FieldValue};

/// Pages that say `Page 1`, `Page 2` and so on. Each links to the next, and has a text field with
/// the name `form.f1`, `form.f2` and so on.
fn sample(count: usize) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let root = doc.new_object_id();
    let group = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let pages: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    let mut fields = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let number = index + 1;
        let text = format!("BT /F 12 Tf 20 100 Td (Page {number}) Tj ET");
        let contents = doc.add_object(Stream::new(Dictionary::new(), text.into_bytes()));
        let link = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Link",
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "Dest" => vec![pages[number % count].into(), "Fit".into()],
        });
        let field = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "Parent" => group,
            "T" => Object::string_literal(format!("f{number}")), "P" => *page,
            "Rect" => vec![20.into(), 20.into(), 120.into(), 40.into()],
        });
        fields.push(field.into());
        doc.objects.insert(
            *page,
            dictionary! {
                "Type" => "Page", "Parent" => root, "Contents" => contents,
                "Annots" => vec![link.into(), field.into()],
            }
            .into(),
        );
    }
    doc.objects.insert(
        group,
        dictionary! { "T" => Object::string_literal("form"), "Kids" => fields }.into(),
    );
    // Size and resources come from the tree, as many programs write it.
    doc.objects.insert(
        root,
        dictionary! {
            "Type" => "Pages", "Count" => count as i64,
            "Kids" => pages.iter().map(|page| Object::from(*page)).collect::<Vec<_>>(),
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F" => font } },
        }
        .into(),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => root,
        "AcroForm" => dictionary! { "Fields" => vec![group.into()] },
    });
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn tools() -> Tools {
    Tools::for_editing(Path::new("/fonts"), 1 << 30)
}

fn pdf(operation: Operation, files: Vec<Vec<u8>>) -> Vec<u8> {
    match run(operation, files, &mut tools()).unwrap() {
        Output::Pdf(pdf) | Output::Filled { pdf, .. } => pdf,
        other => panic!("{other:?}"),
    }
}

/// What each page says, by the text of its content.
fn labels(file: &[u8]) -> Vec<String> {
    let doc = Document::load_mem(file).unwrap();
    doc.page_iter()
        .map(|page| {
            let content = String::from_utf8(doc.get_page_content(page)).unwrap();
            let from = content.find("(Page").unwrap() + 1;
            content[from..].split(')').next().unwrap().to_owned()
        })
        .collect()
}

/// The page that the link on each page leads to, from 1.
fn links(file: &[u8]) -> Vec<Option<usize>> {
    let doc = Document::load_mem(file).unwrap();
    let pages: Vec<ObjectId> = doc.page_iter().collect();
    pages
        .iter()
        .map(|page| {
            let annotations = doc.get_page_annotations(*page).unwrap();
            let link = annotations.iter().find(|link| link.has(b"Dest")).unwrap();
            let target = link.get(b"Dest").unwrap().as_array().unwrap()[0]
                .as_reference()
                .unwrap();
            pages
                .iter()
                .position(|page| *page == target)
                .map(|at| at + 1)
        })
        .collect()
}

fn field_names(file: &[u8]) -> Vec<String> {
    match run(Operation::ExtractForm, vec![file.to_vec()], &mut tools()).unwrap() {
        Output::Fields(fields) => fields.into_iter().map(|field| field.name).collect(),
        other => panic!("{other:?}"),
    }
}

fn range(text: &str) -> PageRange {
    PageRange::parse(text).unwrap()
}

/// Whether a text is in any stream of a file, or in any other object.
fn holds(file: &[u8], text: &str) -> bool {
    Document::load_mem(file)
        .unwrap()
        .objects
        .values()
        .any(|object| {
            let bytes = match object {
                Object::Stream(stream) => stream.get_plain_content().unwrap_or_default(),
                other => format!("{other:?}").into_bytes(),
            };
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
}

#[test]
fn removed_pages_leave_the_file() {
    let file = pdf(Operation::RemovePages(range("2")), vec![sample(3)]);
    assert_eq!(labels(&file), ["Page 1", "Page 3"]);
    assert_eq!(links(&file), [None, Some(1)]);
    assert_eq!(field_names(&file), ["form.f1", "form.f3"]);
    assert!(holds(&file, "Page 3"));
    assert!(!holds(&file, "Page 2"));

    let file = pdf(Operation::ExtractPages(range("3,1")), vec![sample(3)]);
    assert_eq!(labels(&file), ["Page 3", "Page 1"]);
    assert_eq!(links(&file), [Some(2), None]);
    assert_eq!(field_names(&file), ["form.f1", "form.f3"]);
    assert!(!holds(&file, "Page 2"));
}

#[test]
fn merges_files_with_the_same_names() {
    let file = pdf(Operation::Merge, vec![sample(2), sample(1)]);
    assert_eq!(labels(&file), ["Page 1", "Page 2", "Page 1"]);
    assert_eq!(links(&file), [Some(2), Some(1), Some(3)]);
    assert_eq!(field_names(&file), ["form.f1", "form.f2", "form+1.f1"]);
}

#[test]
fn splits_without_mixing_the_parts() {
    let Output::Pdfs(parts) = run(Operation::Split(None), vec![sample(3)], &mut tools()).unwrap()
    else {
        panic!("it gives several files");
    };
    assert_eq!(parts.len(), 3);
    for (index, part) in parts.iter().enumerate() {
        assert_eq!(labels(part), [format!("Page {}", index + 1)]);
        assert_eq!(field_names(part), [format!("form.f{}", index + 1)]);
    }
}

#[test]
fn fills_and_flattens() {
    let fill = |flatten| {
        Operation::FillForm(Fill {
            values: vec![
                ("form.f1".to_owned(), FormValue::Text("Ada".to_owned())),
                ("form.f1.x".to_owned(), FormValue::Text("no".to_owned())),
            ],
            flatten,
        })
    };
    let Output::Filled {
        pdf,
        filled,
        missing,
    } = run(fill(false), vec![sample(1)], &mut tools()).unwrap()
    else {
        panic!("it says what it filled");
    };
    assert_eq!(
        (filled, missing),
        (vec!["form.f1".to_owned()], vec!["form.f1.x".to_owned()])
    );
    let Output::Fields(fields) = run(Operation::ExtractForm, vec![pdf], &mut tools()).unwrap()
    else {
        panic!("it lists fields");
    };
    assert_eq!(fields[0].kind, FieldType::Text);
    assert_eq!(fields[0].value, FieldValue::Text("Ada".to_owned()));

    let Output::Filled { pdf, .. } = run(fill(true), vec![sample(1)], &mut tools()).unwrap() else {
        panic!("it says what it filled");
    };
    assert_eq!(field_names(&pdf), Vec::<String>::new());
    assert!(holds(&pdf, "<416461> Tj"));
}

#[test]
fn says_what_is_wrong() {
    let rotate = || {
        Operation::Rotate(Rotate {
            angle: 90,
            pages: None,
        })
    };
    let refuse = |files| run(rotate(), files, &mut tools()).unwrap_err();
    assert!(matches!(refuse(vec![]), Error::BadRequest(_)));
    assert!(matches!(
        refuse(vec![sample(1), sample(1)]),
        Error::BadRequest(_)
    ));
    assert!(matches!(
        refuse(vec![b"%PDF-1.4".to_vec()]),
        Error::InvalidPdf(_)
    ));
    let order = run(
        Operation::Reorder(vec![1, 9]),
        vec![sample(2)],
        &mut tools(),
    );
    assert_eq!(order, Err(Error::PageOutOfRange { page: 9, pages: 2 }));
}
