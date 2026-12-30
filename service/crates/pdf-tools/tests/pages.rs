//! Places on the page as people see it, documents that keep what they know, and hard cases.

mod common;

use std::time::{Duration, Instant};

use common::{
    assert_refused, build, call, content, get, holds, load, numbers, pages, pdf, pdfs, stream,
    with_trailer,
};
use lopdf::{Document, Object, ObjectId};
use pdf_tools::error::Error;
use serde_json::{Value, json};

/// One page of 600 x 800 that does not start at zero, with a link and a mark at (150, 260).
fn shifted(more: &str) -> Vec<u8> {
    build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
        format!("<</Type/Page/Parent 2 0 R/MediaBox[100 200 700 1000]{more}/Contents 4 0 R/Annots[5 0 R]>>"),
        stream("", "150 260 10 10 re f"),
        "<</Type/Annot/Subtype/Link/Rect[150 260 160 270]/QuadPoints[150 260 160 260 150 270 160 270]/RD[1 1 1 1]>>".to_owned(),
    ])
}

fn page_box(file: &[u8], name: &str) -> Vec<f64> {
    let doc = load(file);
    numbers(
        &doc,
        doc.get_dictionary(pages(&doc)[0])
            .unwrap()
            .get(name.as_bytes())
            .unwrap(),
    )
}

type Matrix = [f64; 6];

fn times(one: Matrix, other: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = one;
    let [g, h, i, j, k, l] = other;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

/// Where the last text of a page starts, and the direction it runs in, in the space of the page.
fn last_text(file: &[u8]) -> ([f64; 2], [f64; 2]) {
    let doc = load(file);
    let (mut now, mut kept, mut text) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], Vec::new(), None);
    for line in content(&doc, pages(&doc)[0]).lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let matrix = || -> Matrix {
            let values: Vec<f64> = words[..6]
                .iter()
                .map(|word| word.parse().unwrap())
                .collect();
            values.try_into().unwrap()
        };
        match words.last() {
            Some(&"q") => kept.push(now),
            Some(&"Q") => now = kept.pop().unwrap(),
            Some(&"cm") => now = times(matrix(), now),
            Some(&"Tm") => text = Some(times(matrix(), now)),
            _ => {}
        }
    }
    let [a, b, _, _, e, f] = text.unwrap();
    ([e, f], [a.round(), b.round()])
}

/// A stamp at the bottom left with a margin of 28 starts there on the page as it is shown.
#[test]
fn stamps_follow_the_visible_page() {
    let options = json!({ "position": "bottom-left", "format": "n" });
    for (more, start, direction) in [
        ("", [128.0, 228.0], [1.0, 0.0]),
        ("/CropBox[150 300 650 900]", [178.0, 328.0], [1.0, 0.0]),
        // A crop box can reach over the paper, where nothing shows.
        ("/CropBox[0 0 650 5000]", [128.0, 228.0], [1.0, 0.0]),
        // Turned to the right, the bottom left of the view is the bottom right of the page.
        ("/Rotate 90", [672.0, 228.0], [0.0, 1.0]),
        ("/Rotate 180", [672.0, 972.0], [-1.0, 0.0]),
        ("/Rotate -90", [128.0, 972.0], [0.0, -1.0]),
        (
            "/Rotate 450/CropBox[150 300 650 900]",
            [622.0, 328.0],
            [0.0, 1.0],
        ),
    ] {
        let (at, towards) = last_text(&pdf("page-numbers", options.clone(), &shifted(more)));
        assert!(
            (at[0] - start[0]).abs() < 0.01 && (at[1] - start[1]).abs() < 0.01,
            "{more}: {at:?}"
        );
        assert_eq!(towards, direction, "{more}");
    }
    let mark = json!({ "text": "x", "position": "top-right", "rotation": 0, "fontSize": 10 });
    let (at, _) = last_text(&pdf("watermark", mark, &shifted("/Rotate 90")));
    // 40 points from the top right of the view: the top left of the page.
    let width = 0.556 * 10.0;
    assert!((at[0] - (100.0 + 40.0 + 9.25)).abs() < 0.01, "{at:?}");
    assert!((at[1] - (1000.0 - 40.0 - width)).abs() < 0.01, "{at:?}");
}

#[test]
fn crop_takes_from_what_is_visible() {
    let margins = json!({ "marginPoints": { "top": 10, "right": 20, "bottom": 30, "left": 40 } });
    for (more, expected) in [
        ("", [140.0, 230.0, 680.0, 990.0]),
        ("/CropBox[150 300 650 900]", [190.0, 330.0, 630.0, 890.0]),
        // The top of the view is the left of the page.
        ("/Rotate 90", [110.0, 240.0, 670.0, 980.0]),
        ("/Rotate 270", [130.0, 220.0, 690.0, 960.0]),
    ] {
        assert_eq!(
            page_box(&pdf("crop", margins.clone(), &shifted(more)), "CropBox"),
            expected,
            "{more}"
        );
    }
    // No margin shows no more than before.
    let same = pdf(
        "crop",
        json!({ "marginPoints": {} }),
        &shifted("/CropBox[150 300 650 900]"),
    );
    assert_eq!(page_box(&same, "CropBox"), [150.0, 300.0, 650.0, 900.0]);
}

fn places(file: &[u8]) -> (Vec<f64>, Vec<f64>, Vec<f64>, String) {
    let doc = load(file);
    let page = pages(&doc)[0];
    let link = doc.get_page_annotations(page).unwrap()[0].clone();
    let list = |key: &[u8]| numbers(&doc, link.get(key).unwrap());
    (
        list(b"Rect"),
        list(b"QuadPoints"),
        list(b"RD"),
        content(&doc, page),
    )
}

#[test]
fn resize_keeps_everything_in_its_place() {
    let result = pdf(
        "resize-pages",
        json!({ "scale": 0.5 }),
        &shifted("/CropBox[150 300 650 900]/TrimBox[100 200 700 1000]"),
    );
    assert_eq!(page_box(&result, "MediaBox"), [100.0, 200.0, 400.0, 600.0]);
    assert_eq!(page_box(&result, "CropBox"), [125.0, 250.0, 375.0, 550.0]);
    assert_eq!(page_box(&result, "TrimBox"), [100.0, 200.0, 400.0, 600.0]);
    let (rect, quads, inset, drawing) = places(&result);
    // 50 to the right of the corner and 60 above it become 25 and 30.
    assert_eq!(rect, [125.0, 230.0, 130.0, 235.0]);
    assert_eq!(
        quads,
        [125.0, 230.0, 130.0, 230.0, 125.0, 235.0, 130.0, 235.0]
    );
    assert_eq!(inset, [0.5, 0.5, 0.5, 0.5]);
    assert!(drawing.contains("0.5 0 0 0.5 50 100 cm"), "{drawing}");
}

#[test]
fn a_new_paper_size_is_for_the_visible_page() {
    let options = |more: Value| {
        let mut options = json!({ "targetSize": "a5" });
        options
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        options
    };
    let result = pdf(
        "page-size-convert",
        options(json!({})),
        &shifted("/CropBox[200 300 620 895]"),
    );
    // The visible part is as large as A5 already.
    assert_eq!(page_box(&result, "MediaBox"), [200.0, 300.0, 620.0, 895.0]);
    assert_eq!(page_box(&result, "CropBox"), [200.0, 300.0, 620.0, 895.0]);
    // On a page that is turned, the paper is turned with it.
    let result = pdf(
        "page-size-convert",
        options(json!({})),
        &shifted("/Rotate 90"),
    );
    assert_eq!(page_box(&result, "MediaBox"), [100.0, 200.0, 695.0, 620.0]);
    // What the crop box hid stays hidden on larger paper.
    for mode in ["scale", "box-only"] {
        let options = json!({ "targetSize": "a3", "fitMode": mode });
        let (.., drawing) = places(&pdf(
            "page-size-convert",
            options,
            &shifted("/CropBox[200 300 620 895]"),
        ));
        assert!(
            drawing.contains("200 300 420 595 re\nW\nn"),
            "{mode}: {drawing}"
        );
    }
}

/// Three pages with an outline, a title, labels, metadata and links of all kinds.
fn known() -> Vec<u8> {
    let page = |annotations: &str| {
        format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Annots[{annotations}]>>")
    };
    let link = |target: &str| format!("<</Type/Annot/Subtype/Link/Rect[0 0 9 9]{target}>>");
    with_trailer(
        &[
            "<</Type/Catalog/Pages 2 0 R/Outlines 6 0 R/Metadata 8 0 R/Lang(de)/Dests<</x[3 0 R/Fit]>>/Names<</Dests<</Names[(x)[4 0 R/Fit]]>>>>/PageLabels<</Nums[0<</S/r>>1<</S/D/P(A-)/St 5>>]>>>>".to_owned(),
            "<</Type/Pages/Count 3/Kids[3 0 R 4 0 R 5 0 R]>>".to_owned(),
            page("10 0 R 11 0 R 12 0 R"),
            page(""),
            page(""),
            "<</Type/Outlines/First 7 0 R/Last 7 0 R/Count 1>>".to_owned(),
            "<</Title(Chapter)/Parent 6 0 R/Dest[4 0 R/Fit]>>".to_owned(),
            stream("/Type/Metadata/Subtype/XML", "<x>kept metadata</x>"),
            "<</Title(The title)/Author(Ada)>>".to_owned(),
            link("/Dest/x"),
            link("/Dest(x)"),
            link("/A<</S/GoTo/D(x)/Next<</S/URI/URI(https://example.com)>>>>"),
        ],
        "/Info 9 0 R",
    )
}

fn target(doc: &Document, page: ObjectId, link: usize) -> ObjectId {
    let link = doc.get_page_annotations(page).unwrap()[link];
    let target = match get(doc, link, "A") {
        Object::Dictionary(action) => get(doc, action, "D"),
        _ => get(doc, link, "Dest"),
    };
    let catalog = doc.catalog().unwrap();
    let target = match target {
        Object::Name(name) => get(
            doc,
            get(doc, catalog, "Dests").as_dict().unwrap(),
            std::str::from_utf8(name).unwrap(),
        ),
        Object::String(..) => {
            let names = get(doc, get(doc, catalog, "Names").as_dict().unwrap(), "Dests")
                .as_dict()
                .unwrap();
            &names.get(b"Names").unwrap().as_array().unwrap()[1]
        }
        other => other,
    };
    target.as_array().unwrap()[0].as_reference().unwrap()
}

#[test]
fn reorder_keeps_the_document() {
    let file = known();
    let result = pdf("reorder", json!({ "order": [3, 1, 2] }), &file);
    let doc = load(&result);
    let order = pages(&doc);
    for word in [
        "Chapter",
        "The title",
        "Ada",
        "kept metadata",
        "https://example.com",
    ] {
        assert!(holds(&result, word), "{word}");
    }
    assert_eq!(target(&doc, order[1], 0), order[1], "a name");
    assert_eq!(target(&doc, order[1], 1), order[2], "a string");
    assert_eq!(target(&doc, order[1], 2), order[2], "an action");
    assert_eq!(labels(&doc), ["A-6", "i", "A-5"]);
    // Labels move with their pages when one is removed, too.
    assert_eq!(
        labels(&load(&pdf("remove-pages", json!({ "pages": "1" }), &file))),
        ["A-5", "A-6"]
    );
}

/// The label of each page. Knows only the styles of `known`.
fn labels(doc: &Document) -> Vec<String> {
    let tree = get(doc, doc.catalog().unwrap(), "PageLabels")
        .as_dict()
        .unwrap();
    let ranges: Vec<(i64, String, bool, i64)> = get(doc, tree, "Nums")
        .as_array()
        .unwrap()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[start, label]| {
            let label = doc.dereference(label).unwrap().1.as_dict().unwrap();
            let prefix = get(doc, label, "P")
                .as_str()
                .map(|text| String::from_utf8_lossy(text).into_owned());
            let roman = get(doc, label, "S")
                .as_name()
                .is_ok_and(|style| style == b"r");
            (
                start.as_i64().unwrap(),
                prefix.unwrap_or_default(),
                roman,
                get(doc, label, "St").as_i64().unwrap_or(1),
            )
        })
        .collect();
    (0..pages(doc).len() as i64)
        .map(|page| {
            let (start, prefix, roman, first) =
                ranges.iter().rfind(|range| range.0 <= page).unwrap();
            let number = first + page - start;
            format!(
                "{prefix}{}",
                if *roman {
                    "i".repeat(number as usize)
                } else {
                    number.to_string()
                }
            )
        })
        .collect()
}

#[test]
fn links_keep_their_meaning_in_new_files() {
    let file = known();
    let doc = load(&pdf("extract-pages", json!({ "pages": "1,2" }), &file));
    let order = pages(&doc);
    assert_eq!(target(&doc, order[0], 0), order[0], "a name");
    assert_eq!(target(&doc, order[0], 1), order[1], "a string");
    assert_eq!(target(&doc, order[0], 2), order[1], "an action");
    assert!(holds(
        &pdf("extract-pages", json!({ "pages": "1" }), &file),
        "https://example.com"
    ));
}

#[test]
fn layers_keep_their_rules() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/OCProperties 7 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Contents 4 0 R/Resources<</Properties<</A 5 0 R/B 6 0 R>>>>>>".to_owned(),
        stream("", "/OC /A BDC EMC /OC /B BDC EMC"),
        "<</Type/OCG/Name(screen)/Usage<</Print<</PrintState/OFF>>>>>>".to_owned(),
        "<</Type/OCG/Name(other)>>".to_owned(),
        "<</OCGs[5 0 R 6 0 R]/D<</Order[5 0 R]/RBGroups[[5 0 R 6 0 R]]/Locked[6 0 R]/AS[<</Event/Print/Category[/Print]/OCGs[5 0 R]>>]>>>>".to_owned(),
    ]);
    for (result, count) in [
        (pdf("extract-pages", json!({ "pages": "1" }), &file), 1),
        (pdf("reorder", json!({ "order": [1] }), &file), 1),
        (
            match call("merge", json!({}), &[&file, &file]).unwrap() {
                pdf_tools::operations::Output::Pdf(pdf) => pdf,
                other => panic!("{other:?}"),
            },
            2,
        ),
    ] {
        let doc = load(&result);
        let layers = get(&doc, doc.catalog().unwrap(), "OCProperties")
            .as_dict()
            .unwrap();
        let config = get(&doc, layers, "D").as_dict().unwrap();
        let list = |key: &str| get(&doc, config, key).as_array().unwrap().len();
        assert_eq!(
            get(&doc, layers, "OCGs").as_array().unwrap().len(),
            2 * count
        );
        assert_eq!(
            (list("AS"), list("RBGroups"), list("Locked")),
            (count, count, count)
        );
        let rule = get(&doc, config, "AS").as_array().unwrap()[0]
            .as_dict()
            .unwrap()
            .clone();
        let group = get(&doc, &rule, "OCGs").as_array().unwrap()[0]
            .as_reference()
            .unwrap();
        assert_eq!(
            get(&doc, doc.get_dictionary(group).unwrap(), "Name")
                .as_str()
                .unwrap(),
            b"screen"
        );
    }
}

#[test]
fn attributes_from_far_up_the_tree() {
    let depth = 300;
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R]/MediaBox[0 0 123 456]/Rotate 90/CropBox[1 1 9 9]/Resources<</Marker true>>>>".to_owned(),
    ];
    for level in 0..depth {
        let id = level + 3;
        let kids = if level + 1 == depth {
            format!("{0} 0 R {0} 0 R", id + 1)
        } else {
            format!("{} 0 R", id + 1)
        };
        objects.push(format!(
            "<</Type/Pages/Count 2/Parent {} 0 R/Kids[{kids}]>>",
            id - 1
        ));
    }
    objects.push(format!("<</Type/Page/Parent {} 0 R>>", depth + 2));
    let doc = load(&pdf(
        "extract-pages",
        json!({ "pages": "1" }),
        &build(&objects),
    ));
    let page = doc.get_dictionary(pages(&doc)[0]).unwrap();
    assert_eq!(
        numbers(&doc, page.get(b"MediaBox").unwrap()),
        [0.0, 0.0, 123.0, 456.0]
    );
    assert_eq!(
        numbers(&doc, page.get(b"CropBox").unwrap()),
        [1.0, 1.0, 9.0, 9.0]
    );
    assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
}

#[test]
fn odd_references_and_numbers_do_not_end_the_worker() {
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Count 1/Kids[3 0 R]>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]>>",
        "5 0 R",
        "<</Author(Ada)>>",
    ];
    let chain = with_trailer(&objects, "/Info 4 0 R");
    let result = pdf("metadata", json!({ "title": "New" }), &chain);
    assert!(holds(&result, "New") && holds(&result, "Ada"));
    let number = with_trailer(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            objects[1],
            objects[2],
            "42",
        ],
        "/Info 4 0 R",
    );
    assert!(call("rotate", json!({ "angle": 90 }), &[&number]).is_ok());

    // An object with the highest number there is, in a stream of objects.
    let member = "4294967295 0 <<>>";
    let table: Vec<u8> = [[0, 0, 0], [1, 0, 9], [1, 0, 60], [1, 0, 0]].concat();
    drop(table);
    let mut file = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in [
        objects[0].to_owned(),
        objects[1].to_owned(),
        objects[2].to_owned(),
        stream("/Type/ObjStm/N 1/First 13", member),
    ]
    .iter()
    .enumerate()
    {
        offsets.push(file.len());
        file.extend(format!("{} 0 obj\n{body}\nendobj\n", index + 1).bytes());
    }
    let start = file.len();
    let mut rows = vec![0_u8, 0, 0, 0];
    for offset in &offsets {
        rows.extend([1, (offset >> 8) as u8, *offset as u8, 0]);
    }
    rows.extend([1, (start >> 8) as u8, start as u8, 0]);
    rows.extend([2, 0, 4, 0]);
    file.extend(
        format!("5 0 obj\n<</Type/XRef/Size 6/W[1 2 1]/Index[0 6 4294967295 1]/Root 1 0 R/Length {}>>\nstream\n", rows.len())
            .bytes(),
    );
    file.extend(rows);
    file.extend(format!("\nendstream\nendobj\nstartxref\n{start}\n%%EOF").bytes());
    for (name, options) in [
        ("rotate", json!({ "angle": 90 })),
        ("watermark", json!({ "text": "x" })),
        ("extract-pages", json!({ "pages": "1" })),
    ] {
        let result = call(name, options, &[&file]);
        assert!(
            !matches!(result, Err(Error::Failed(_))),
            "{name}: {result:?}"
        );
    }
}

#[test]
fn work_has_limits() {
    // One page, listed very often: 300 000 pages from a file of 2 MB.
    let kids = "3 0 R ".repeat(300_000);
    let many = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!("<</Type/Pages/Count 300000/Kids[{kids}]>>"),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]>>".to_owned(),
    ]);
    let began = Instant::now();
    assert_eq!(
        call("rotate", json!({ "angle": 90 }), &[&many])
            .unwrap_err()
            .status(),
        422
    );
    let page = |count: usize| {
        let kids: Vec<String> = (0..count)
            .map(|index| format!("{} 0 R", index + 3))
            .collect();
        let mut objects = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            format!("<</Type/Pages/Count {count}/Kids[{}]>>", kids.join(" ")),
        ];
        objects.extend(
            (0..count).map(|_| "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]>>".to_owned()),
        );
        build(&objects)
    };
    // Ranges that say the same again and again.
    let file = page(2000);
    let ranges = vec!["1-2000"; 20_000];
    let error = call(
        "split",
        json!({ "mode": "ranges", "ranges": ranges }),
        &[&file],
    )
    .unwrap_err();
    assert_eq!(error.status(), 400);
    let again = "2-2000,".repeat(100_000) + "1";
    assert!(call("extract-pages", json!({ "pages": again }), &[&file]).is_ok());
    // A file for each of many pages is not more than so many files.
    assert_eq!(pdfs("split", json!({ "mode": "each" }), &file).len(), 2000);
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn a_split_stops_when_it_gets_too_large() {
    let noise: String = (0..400_000_u32)
        .map(|index| char::from(b'a' + (index.wrapping_mul(2_654_435_761) >> 24) as u8 % 26))
        .collect();
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Contents 4 0 R>>".to_owned(),
        stream("", &noise),
    ]);
    let operation = pdf_tools::operations::Operation::parse(
        "split",
        &json!({ "mode": "ranges", "ranges": vec!["1"; 1000] }),
    );
    let mut tools =
        pdf_tools::operations::Tools::for_editing(std::path::Path::new("/fonts"), 16 << 20);
    let error = pdf_tools::operations::run(operation.unwrap().unwrap(), vec![file], &mut tools)
        .unwrap_err();
    assert_eq!((error.status(), error.code()), (422, "output_too_large"));
}

#[test]
fn page_numbers_have_the_limit_of_javascript() {
    let file = known();
    let refused = call(
        "reorder",
        json!({ "order": [9_007_199_254_740_992_u64, 1, 2] }),
        &[&file],
    );
    assert_eq!(refused.unwrap_err().code(), "bad_request");
    let refused = call(
        "reorder",
        json!({ "order": [9_007_199_254_740_991_u64, 1, 2] }),
        &[&file],
    );
    assert_eq!(refused.unwrap_err().code(), "PAGE_OUT_OF_RANGE");
}

#[test]
fn a_document_without_pages_is_refused() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Count 0/Kids[]>>",
    ]);
    let error = call("split", json!({ "mode": "each" }), &[&file]).unwrap_err();
    assert_eq!(error.code(), "INVALID_PDF");
}

#[test]
fn metadata_changes_everywhere() {
    let packet = |body: &str| {
        format!(
            "<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>{body}</rdf:RDF></x:xmpmeta><?xpacket end='w'?>"
        )
    };
    let standard = packet(
        "<rdf:Description rdf:about='' xmlns:dc='http://purl.org/dc/elements/1.1/' xmlns:pdf='http://ns.adobe.com/pdf/1.3/' xmlns:pdfaid='http://www.aiim.org/pdfa/ns/id/' pdf:Producer='Old producer' pdfaid:part='2'><dc:creator><rdf:Seq><rdf:li>Old author</rdf:li></rdf:Seq></dc:creator><dc:title><rdf:Alt><rdf:li xml:lang='x-default'>Same title</rdf:li></rdf:Alt></dc:title></rdf:Description>",
    );
    let other = packet(
        "<rdf:Description xmlns:q='http://purl.org/dc/elements/1.1/'><q:creator>Old author</q:creator></rdf:Description>",
    );
    let custom = packet(
        "<rdf:Description xmlns:pdfx='http://ns.adobe.com/pdfx/1.3/'><pdfx:Writer>Old author</pdfx:Writer></rdf:Description>",
    );
    for (name, packet) in [
        ("standard", &standard),
        ("another prefix", &other),
        ("another place", &custom),
    ] {
        let file = with_trailer(
            &[
                "<</Type/Catalog/Pages 2 0 R/Metadata 5 0 R>>".to_owned(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]>>".to_owned(),
                "<</Author(Old author)/Title(Same title)/Producer(Old producer)>>".to_owned(),
                stream("/Type/Metadata/Subtype/XML", packet),
            ],
            "/Info 4 0 R",
        );
        let result = pdf(
            "metadata",
            json!({ "author": "New author", "producer": "New" }),
            &file,
        );
        assert!(holds(&result, "New author"), "{name}");
        assert!(!holds(&result, "Old author"), "{name}");
        assert!(!holds(&result, "Old producer"), "{name}");
        assert!(holds(&result, "Same title"), "{name}");
        if name == "standard" {
            assert!(holds(&result, "pdfaid:part"), "what was not changed stays");
        }
    }
}

/// Review 19: larger paper must not show what the crop box cut off of a comment.
#[test]
fn comments_over_the_edge() {
    let file = |rect: &str, more: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/CropBox[0 0 100 100]/Annots[4 0 R]>>"
                .to_owned(),
            format!("<</Type/Annot/Rect[{rect}]{more}/AP<</N 5 0 R>>>>"),
            stream(
                "/Type/XObject/Subtype/Form/BBox[0 0 50 50]",
                "1 0 0 rg 10 0 40 50 re f",
            ),
        ])
    };
    let options = json!({ "targetSize": "a5", "fitMode": "box-only" });
    let over = "90 20 140 70";
    for (rect, more) in [
        (over, "/Subtype/Stamp"),
        // A link with a look, and what is seen only in print.
        (over, "/Subtype/Link"),
        (over, "/Subtype/Stamp/F 36"),
        ("50 20 100.5 70", "/Subtype/Stamp"),
    ] {
        assert_refused("page-size-convert", options.clone(), &file(rect, more));
    }
    let flags = |file: &[u8]| {
        let doc = load(file);
        let note = doc.get_page_annotations(pages(&doc)[0]).unwrap()[0].clone();
        (
            get(&doc, &note, "F").as_i64().unwrap_or(0),
            numbers(&doc, note.get(b"Rect").unwrap()),
        )
    };
    // Inside, over it by the width of a line, hidden, and a link, which has only its place.
    for (rect, more, expected) in [
        (
            "50 20 90 70",
            "/Subtype/Stamp",
            (0, vec![50.0, 20.0, 90.0, 70.0]),
        ),
        (
            "20 20 20 20",
            "/Subtype/Stamp",
            (0, vec![20.0, 20.0, 20.0, 20.0]),
        ),
        (
            over,
            "/Subtype/Stamp/F 2",
            (2, vec![90.0, 20.0, 140.0, 70.0]),
        ),
        (
            "120 20 140 70",
            "/Subtype/Stamp",
            (2, vec![120.0, 20.0, 140.0, 70.0]),
        ),
        (
            over,
            "/Subtype/Stamp/F 32",
            (32, vec![90.0, 20.0, 140.0, 70.0]),
        ),
    ] {
        let result = pdf("page-size-convert", options.clone(), &file(rect, more));
        assert_eq!(flags(&result), expected, "{rect} {more}");
    }
    // A link without a look has only its place.
    let link = String::from_utf8(file(over, "/Subtype/Link")).unwrap();
    let link = link.replace("/AP<</N 5 0 R>>", "               ");
    let result = pdf("page-size-convert", options, link.as_bytes());
    assert_eq!(flags(&result), (0, vec![90.0, 20.0, 100.0, 70.0]));
}

/// Review 20A: two lists have the same name. When one place goes, the other is not taken for it.
#[test]
fn a_link_never_changes_its_target() {
    let target_of = |file: &[u8], link: usize| {
        let doc = load(file);
        let page = pages(&doc)[0];
        let link = doc.get_page_annotations(page).unwrap()[link].clone();
        (
            link.has(b"Dest"),
            get(&doc, &link, "A").as_dict().ok().cloned(),
        )
    };
    let rest = pdf("remove-pages", json!({ "pages": "2" }), &known());
    assert!(
        target_of(&rest, 0).0,
        "the first name is on a page that stays"
    );
    assert!(!target_of(&rest, 1).0);
    let action = target_of(&rest, 2).1.unwrap();
    assert_eq!(
        action.get(b"S").unwrap().as_name().unwrap(),
        b"URI",
        "what follows stays"
    );

    // Buttons have lists of actions.
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/Names<</Dests<</Names[(x)[4 0 R/Fit]]>>>>>>",
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]>>",
        "<</Type/Page/Parent 2 0 R/Annots[5 0 R]>>",
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/T(b)/Rect[0 0 9 9]/AA<</U<</S/GoTo/D(x)>>>>>>",
    ]);
    let both = load(&pdf("extract-pages", json!({ "pages": "1,2" }), &file));
    let order = pages(&both);
    let button = both.get_page_annotations(order[0]).unwrap()[0];
    let actions = get(&both, button, "AA").as_dict().unwrap();
    let action = get(&both, actions, "U").as_dict().unwrap();
    assert_eq!(
        get(&both, action, "D").as_array().unwrap()[0]
            .as_reference()
            .unwrap(),
        order[1]
    );
}

/// Review 20B: the first page stays the first.
#[test]
fn labels_from_the_first_page_on() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/PageLabels<</Nums[0<</S/r>>]>>>>",
        "<</Type/Pages/Count 3/Kids[3 0 R 4 0 R 5 0 R]/MediaBox[0 0 90 90]>>",
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Page/Parent 2 0 R>>",
    ]);
    let rest = pdf("remove-pages", json!({ "pages": "3" }), &file);
    assert_eq!(labels(&load(&rest)), ["i", "ii"]);
    let other = pdf("reorder", json!({ "order": [1, 3, 2] }), &file);
    assert_eq!(labels(&load(&other)), ["i", "iii", "ii"]);
}

/// Review 20C: a button acts on the fields of its own file.
#[test]
fn buttons_of_merged_forms() {
    let file = |action: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R 5 0 R]>>>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]/MediaBox[0 0 90 90]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/Annots[4 0 R 5 0 R]>>".to_owned(),
            "<</Type/Annot/Subtype/Widget/FT/Tx/T(f)/Rect[0 0 9 9]>>".to_owned(),
            format!("<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/T(b)/Rect[0 20 9 29]{action}>>"),
        ])
    };
    let merge = |action: &str| -> pdf_tools::error::Result<Document> {
        let file = file(action);
        match call("merge", json!({}), &[&file, &file])? {
            pdf_tools::operations::Output::Pdf(pdf) => Ok(load(&pdf)),
            other => panic!("{other:?}"),
        }
    };
    for (action, key, count) in [
        ("/A<</S/ResetForm/Fields[(f)]>>", "Fields", 1),
        (
            "/A<</S/SubmitForm/F(https://example.com)/Fields[(f)(nobody)]>>",
            "Fields",
            1,
        ),
        ("/A<</S/Hide/T(f)>>", "T", 1),
        (
            "/A<</S/URI/URI(x)/Next<</S/ResetForm/Fields[(f)]>>>>",
            "Fields",
            1,
        ),
        // Without a list it is for the whole form, which was one file.
        ("/A<</S/ResetForm>>", "Fields", 2),
    ] {
        let doc = merge(action).unwrap();
        for page in pages(&doc) {
            let widgets = doc.get_object(page).unwrap().as_dict().unwrap();
            let widgets = get(&doc, widgets, "Annots").as_array().unwrap();
            let button = doc.dereference(&widgets[1]).unwrap().1.as_dict().unwrap();
            let mut action = get(&doc, button, "A").as_dict().unwrap();
            if let Ok(next) = get(&doc, action, "Next").as_dict() {
                action = next;
            }
            let named = get(&doc, action, key).as_array().unwrap();
            assert_eq!(named.len(), count);
            assert_eq!(named[0], widgets[0], "the field on the same page");
        }
    }
    for all_but in ["/Fields[(f)]", "/Fields[]", ""] {
        for kind in ["ResetForm", "SubmitForm"] {
            let action = format!("/A<</S/{kind}/Flags 1{all_but}>>");
            assert_eq!(merge(&action).unwrap_err().status(), 422, "{action}");
        }
    }
}

/// Review 21: a rule for a layer that is gone, and rules that mean all layers of their file.
#[test]
fn layer_rules_keep_their_reach() {
    let file = |more: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R/OCProperties 7 0 R>>".to_owned(),
            "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]/Resources<</Properties<</A 5 0 R/B 6 0 R>>>>>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/Contents 8 0 R>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/Contents 9 0 R>>".to_owned(),
            "<</Type/OCG/Name(A)>>".to_owned(),
            "<</Type/OCG/Name(B)>>".to_owned(),
            format!("<</OCGs[5 0 R 6 0 R]{more}>>"),
            stream("", "/OC /A BDC EMC"),
            stream("", "/OC /B BDC EMC"),
        ])
    };
    let layers = |doc: &Document| {
        get(doc, doc.catalog().unwrap(), "OCProperties")
            .as_dict()
            .unwrap()
            .clone()
    };
    let count = |doc: &Document, dict: &lopdf::Dictionary, key: &str| {
        get(doc, dict, key).as_array().map_or(0, Vec::len)
    };
    let rule = file(
        "/D<</AS[<</Event/View/Category[/View]/OCGs[6 0 R]>><</Event/Print/Category[/Print]/OCGs[5 0 R]>>]>>",
    );
    for (name, options) in [
        ("extract-pages", json!({ "pages": "1" })),
        ("remove-pages", json!({ "pages": "2" })),
    ] {
        let doc = load(&pdf(name, options, &rule));
        let config = get(&doc, &layers(&doc), "D").as_dict().unwrap().clone();
        let rules = get(&doc, &config, "AS").as_array().unwrap().clone();
        assert_eq!(rules.len(), 1, "{name}");
        assert_eq!(count(&doc, rules[0].as_dict().unwrap(), "OCGs"), 1);
    }
    let open = file(
        "/D<</AS[<</Event/View/Category[/View]>>]>>/Configs[<</Name(print)/BaseState/OFF/ON[5 0 R]>>]",
    );
    let plain = file("/D<</OFF[5 0 R]>>");
    let merged = match call("merge", json!({}), &[&open, &plain]).unwrap() {
        pdf_tools::operations::Output::Pdf(pdf) => load(&pdf),
        other => panic!("{other:?}"),
    };
    let layers = layers(&merged);
    assert_eq!(count(&merged, &layers, "OCGs"), 4);
    let config = get(&merged, &layers, "D").as_dict().unwrap();
    assert_eq!(count(&merged, config, "OFF"), 1);
    let rules = get(&merged, config, "AS").as_array().unwrap();
    assert_eq!(
        count(&merged, rules[0].as_dict().unwrap(), "OCGs"),
        2,
        "those of its file"
    );
    let others = get(&merged, &layers, "Configs").as_array().unwrap();
    let other = merged.dereference(&others[0]).unwrap().1.as_dict().unwrap();
    assert_eq!(
        (count(&merged, other, "ON"), count(&merged, other, "OFF")),
        (1, 1)
    );
    assert_eq!(
        get(&merged, other, "BaseState").as_name().unwrap(),
        b"Unchanged"
    );
}

/// Review 18: things that lead to themselves, and letters of several bytes.
#[test]
fn endless_lists_and_wide_letters() {
    let note = |more: &str, sixth: &str| {
        with_trailer(
            &[
                "<</Type/Catalog/Pages 2 0 R/Metadata 7 0 R/OCProperties 8 0 R>>".to_owned(),
                "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]>>".to_owned(),
                "<</Type/Page/Parent 2 0 R/Annots[5 0 R]/Contents 10 0 R/Resources<</Properties<</L 9 0 R>>>>>>".to_owned(),
                "<</Type/Page/Parent 2 0 R>>".to_owned(),
                format!("<</Type/Annot/Subtype/Ink/Rect[0 0 9 9]{more}>>"),
                sixth.to_owned(),
                stream("/Type/Metadata/Subtype/XML", "<x>éhttp://ns.adobe.com/pdf/1.3/ é\"http://ns.adobe.com/pdf/1.3/</x>"),
                "<</OCGs[9 0 R]/D<</Order[9 0 R]>>>>".to_owned(),
                "<</Type/OCG/Name(l)>>".to_owned(),
                stream("", "/OC /L BDC EMC"),
            ],
            "",
        )
    };
    let half = json!({ "scale": 0.5 });
    assert_refused(
        "resize-pages",
        half.clone(),
        &note("/InkList 6 0 R", "[6 0 R]"),
    );
    assert!(
        call(
            "resize-pages",
            half,
            &[&note("/InkList 6 0 R", "[[1 2 3 4]]")]
        )
        .is_ok()
    );
    assert!(call("metadata", json!({ "title": "x" }), &[&note("", "null")]).is_ok());
    // Each action leads twice to the next, which is itself.
    let action = "<</S/URI/URI(x)/Next[6 0 R 6 0 R]>>";
    let began = Instant::now();
    for (name, options) in [
        ("extract-pages", json!({ "pages": "1" })),
        ("remove-pages", json!({ "pages": "2" })),
        ("merge", json!({})),
    ] {
        assert_refused(name, options, &note("/A 6 0 R", action));
    }
    // Each leads twice to the next, and the last to nothing: far more ways than actions.
    let mut chain = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]/MediaBox[0 0 90 90]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Annots[4 0 R]>>".to_owned(),
        "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/A 5 0 R>>".to_owned(),
    ];
    chain.extend((6..46).map(|next| format!("<</S/URI/URI(x)/Next[{next} 0 R {next} 0 R]>>")));
    chain.push("<</S/URI/URI(x)>>".to_owned());
    assert_refused("extract-pages", json!({ "pages": "1" }), &build(&chain));
    // The same for the order of layers.
    let mut chain = vec![
        "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[5 0 R]/D<</Order 6 0 R>>>>>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]/MediaBox[0 0 90 90]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Properties<</L 5 0 R>>>>>>"
            .to_owned(),
        stream("", "/OC /L BDC EMC"),
        "<</Type/OCG/Name(l)>>".to_owned(),
    ];
    chain.extend((7..47).map(|next| format!("[{next} 0 R {next} 0 R]")));
    chain.push("[5 0 R]".to_owned());
    assert_refused("extract-pages", json!({ "pages": "1" }), &build(&chain));
    // A group of fields that is its own parent.
    let own = "<</Type/Annot/Subtype/Widget/T(f)/Parent 6 0 R/Rect[0 0 9 9]>>";
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R]>>>>",
        "<</Type/Pages/Count 1/Kids[3 0 R]/MediaBox[0 0 90 90]>>",
        "<</Type/Page/Parent 2 0 R/Annots[4 0 R]>>",
        own,
        "null",
        "<</Parent 6 0 R/T(g)/Kids[4 0 R 6 0 R]>>",
    ]);
    assert!(call("forms-flatten", json!({}), &[&file]).is_ok());
    assert!(began.elapsed() < Duration::from_secs(20));
}

/// Review 17: the work grows with what is asked for, not with the pages times the parts.
#[test]
fn many_parts_of_a_large_document() {
    let count = 60_000;
    let kids: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", index * 2 + 3))
        .collect();
    let fields: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", index * 2 + 4))
        .collect();
    let mut objects = vec![
        format!(
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[{}]>>>>",
            fields.join(" ")
        ),
        format!(
            "<</Type/Pages/Count {count}/Kids[{}]/MediaBox[0 0 90 90]>>",
            kids.join(" ")
        ),
    ];
    for index in 0..count {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/Annots[{} 0 R]>>",
            index * 2 + 4
        ));
        objects.push(format!(
            "<</Type/Annot/Subtype/Widget/FT/Tx/T(f{index})/Rect[0 0 9 9]>>"
        ));
    }
    let file = build(&objects);
    let parts = |ranges: Vec<String>| {
        let began = Instant::now();
        let made = pdfs(
            "split",
            json!({ "mode": "ranges", "ranges": ranges }),
            &file,
        )
        .len();
        (made, began.elapsed())
    };
    let (_, one) = parts(vec!["1".to_owned()]);
    let many = (0..20_000).map(|index| (index * 3 + 1).to_string());
    let (made, all) = parts(many.collect());
    assert_eq!(made, 20_000);
    assert!(
        all < one * 4 + Duration::from_secs(2),
        "{one:?} and {all:?}"
    );
}

/// Review 17: a list of images for all pages, of which each uses one.
#[test]
fn many_pages_with_one_long_list() {
    let count = 1500;
    let kids: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", index * 2 + 4))
        .collect();
    let names: Vec<String> = (0..count * 100)
        .map(|index| format!("/X{index} 3 0 R"))
        .collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!(
            "<</Type/Pages/Count {count}/Kids[{}]/MediaBox[0 0 90 90]/Resources<</XObject<<{}>>>>>>",
            kids.join(" "),
            names.join(" ")
        ),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(x) Tj"),
    ];
    for index in 0..count {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/Contents {} 0 R>>",
            index * 2 + 5
        ));
        objects.push(stream(
            "",
            &format!(
                "/X{index} Do {}",
                "BI /W 1 /H 1 /BPC 8 /CS /G ID x EI\n".repeat(200)
            ),
        ));
    }
    let file = build(&objects);
    let began = Instant::now();
    let parts = pdfs("split", json!({ "mode": "each" }), &file);
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert!(holds(&parts[7], "/X7") && !holds(&parts[7], "/X8"));
}

/// Where links, names and bookmarks lead moves with what is on the page.
#[test]
fn places_move_with_the_page() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/Outlines 7 0 R/OpenAction[3 0 R/FitH 260]/Dests<</old[3 0 R/FitV 150]>>/Names<</Dests<</Names[(n)<</D[3 0 R/XYZ 150 260 2]>>(o)[4 0 R/XYZ 150 260 2]]>>>>>>",
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[100 200 700 1000]>>",
        "<</Type/Page/Parent 2 0 R/Annots[5 0 R 6 0 R]>>",
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Annot/Subtype/Link/Rect[150 260 160 270]/Dest[3 0 R/XYZ 150 260 null]>>",
        "<</Type/Annot/Subtype/Link/Rect[150 260 160 270]/A<</S/GoTo/D[3 0 R/FitR 150 260 9 0 R 460]>>>>",
        "<</Type/Outlines/First 8 0 R/Last 8 0 R/Count 1>>",
        "<</Title(x)/Parent 7 0 R/Dest 10 0 R>>",
        "250",
        "[3 0 R/XYZ null 260 0]",
    ]);
    // Object numbers stay, so each place is where it was.
    let places = |name: &str, options: Value| -> Vec<Vec<Option<f64>>> {
        let doc = load(&pdf(name, options, &file));
        let list = |object: &Object| -> Vec<Option<f64>> {
            let list = doc.dereference(object).unwrap().1;
            let list = list.as_dict().map_or(list, |dict| get(&doc, dict, "D"));
            list.as_array().unwrap()[2..]
                .iter()
                .map(|item| doc.dereference(item).unwrap().1.as_float_f64().ok())
                .collect()
        };
        let catalog = doc.catalog().unwrap();
        let names = get(
            &doc,
            get(&doc, catalog, "Names").as_dict().unwrap(),
            "Dests",
        )
        .as_dict()
        .unwrap();
        let names = get(&doc, names, "Names").as_array().unwrap();
        let entry =
            |number: u32, key: &str| get(&doc, doc.get_dictionary((number, 0)).unwrap(), key);
        vec![
            list(entry(5, "Dest")),
            list(entry(6, "A")),
            list(entry(8, "Dest")),
            list(&names[1]),
            list(&names[3]),
            list(get(&doc, catalog, "OpenAction")),
            list(get(
                &doc,
                get(&doc, catalog, "Dests").as_dict().unwrap(),
                "old",
            )),
        ]
    };
    let numbers = |numbers: &[f64]| numbers.iter().copied().map(Some).collect::<Vec<_>>();
    let half = places("resize-pages", json!({ "scale": 0.5, "pages": "1" }));
    assert_eq!(
        half,
        [
            vec![Some(125.0), Some(230.0), None],
            numbers(&[125.0, 230.0, 175.0, 330.0]),
            vec![None, Some(230.0), Some(0.0)],
            numbers(&[125.0, 230.0, 2.0]),
            // The page that was not made smaller.
            numbers(&[150.0, 260.0, 2.0]),
            numbers(&[230.0]),
            numbers(&[125.0]),
        ]
    );
    let factor: f64 = 420.0 / 600.0;
    let converted = places("page-size-convert", json!({ "targetSize": "a5" }));
    let at = converted[0][0].unwrap();
    assert!((at - (100.0 + 50.0 * factor)).abs() < 1.0, "{at}");
}

/// A crop box beside the paper says nothing that readers agree on.
#[test]
fn a_crop_box_beside_the_paper() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Count 1/Kids[3 0 R]>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/CropBox[250 250 300 300]>>",
    ]);
    for (name, options) in [
        ("crop", json!({ "marginPoints": {} })),
        ("watermark", json!({ "text": "x" })),
        ("page-numbers", json!({})),
        ("page-size-convert", json!({ "targetSize": "a5" })),
    ] {
        assert_refused(name, options, &file);
    }
    assert!(call("rotate", json!({ "angle": 90 }), &[&file]).is_ok());
}

/// What follows a link that leads nowhere any more is one action again, with the others after it.
#[test]
fn a_list_of_actions_after_a_lost_link() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/Names<</Dests<</Names[(x)[4 0 R/Fit]]>>>>>>",
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]>>",
        "<</Type/Page/Parent 2 0 R/Annots[5 0 R]>>",
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/A<</S/GoTo/D(x)/Next[<</S/URI/URI(https://example.com/a)/Next<</S/URI/URI(https://example.com/c)>>>><</S/URI/URI(https://example.com/b)>>]>>>>",
    ]);
    let doc = load(&pdf("remove-pages", json!({ "pages": "2" }), &file));
    let link = doc.get_page_annotations(pages(&doc)[0]).unwrap()[0];
    let first = get(&doc, link, "A").as_dict().unwrap();
    let address = |action: &lopdf::Dictionary| get(&doc, action, "URI").as_str().unwrap().to_vec();
    assert_eq!(address(first), b"https://example.com/a");
    let next: Vec<_> = get(&doc, first, "Next")
        .as_array()
        .unwrap()
        .iter()
        .map(|action| address(doc.dereference(action).unwrap().1.as_dict().unwrap()))
        .collect();
    assert_eq!(next, [b"https://example.com/c", b"https://example.com/b"]);
}

/// The parts of a split stop at the smaller of what the memory and the answer allow.
#[test]
fn a_split_stops_at_the_largest_output() {
    let noise: String = (0..400_000_u32)
        .map(|index| char::from(b'a' + (index.wrapping_mul(2_654_435_761) >> 24) as u8 % 26))
        .collect();
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Contents 4 0 R>>".to_owned(),
        stream("", &noise),
    ]);
    let split = |output: u64| {
        let options = json!({ "mode": "ranges", "ranges": vec!["1"; 20] });
        let operation = pdf_tools::operations::Operation::parse("split", &options);
        let mut tools = common::tools().with_largest_output(output);
        pdf_tools::operations::run(operation.unwrap().unwrap(), vec![file.clone()], &mut tools)
    };
    assert!(split(100 << 20).is_ok());
    assert_eq!(split(1 << 20).unwrap_err().code(), "output_too_large");
}

/// Entries for filters that lead to one list again and again.
#[test]
fn filter_entries_without_end() {
    let again = |item: &str| format!("[{}]", format!("{item} ").repeat(3000));
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]/Resources<</XObject<</X 5 0 R>>>>>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R>>".to_owned(),
        "<</Type/Page/Parent 2 0 R>>".to_owned(),
        stream("/Filter/FlateDecode/DecodeParms 6 0 R", "x"),
        again("7 0 R"),
        again("8 0 R"),
        again("<</Columns 3>>"),
    ]);
    let began = Instant::now();
    assert_refused("extract-pages", json!({ "pages": "1" }), &file);
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
}

/// Every page of a large document gets new paper in time that grows with the pages.
#[test]
fn new_paper_for_many_pages() {
    let count = 40_000;
    let kids: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", index + 3))
        .collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!(
            "<</Type/Pages/Count {count}/Kids[{}]/MediaBox[0 0 90 90]>>",
            kids.join(" ")
        ),
    ];
    objects.extend((0..count).map(|_| "<</Type/Page/Parent 2 0 R/Annots[]>>".to_owned()));
    let file = build(&objects);
    let began = Instant::now();
    pdf("page-size-convert", json!({ "targetSize": "a5" }), &file);
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
}
