//! Nothing of a page that was left out may be in a result, wherever the file had it.

mod common;

use common::{assert_refused, build, call, content, get, holds, load, pages, pdf, pdfs, stream};
use serde_json::json;

const LETTER: &str = "/Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]";

/// What each way to leave the second of two pages out makes of a file.
fn without_second(file: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    let mut parts = pdfs("split", json!({ "mode": "each" }), file);
    let second = parts.remove(1);
    assert!(
        holds(&second, "SECRET") || holds(&second, "HIDDEN"),
        "the second page keeps its own"
    );
    vec![
        ("split", parts.remove(0)),
        (
            "extract",
            pdf("extract-pages", json!({ "pages": "1" }), file),
        ),
        ("remove", pdf("remove-pages", json!({ "pages": "2" }), file)),
    ]
}

fn assert_gone(file: &[u8], words: &[&str]) {
    for word in words {
        assert!(holds(file, word), "the source has {word}");
    }
    for (way, result) in without_second(file) {
        for word in words {
            assert!(!holds(&result, word), "{way} keeps {word}");
        }
        assert!(holds(&result, "PUBLIC"), "{way} keeps the first page");
        assert_eq!(pages(&load(&result)).len(), 1);
    }
}

#[test]
fn shared_resources() {
    // Both pages inherit one dictionary. The public form is drawn by name, and draws another.
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 600 800]/Resources 5 0 R>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 7 0 R>>".to_owned(),
        "<</XObject 8 0 R/Font<</F 9 0 R/G 13 0 R>>/Pattern<</P 14 0 R>>/ExtGState<</S 15 0 R>>/Properties<</M<</Note(SECRET note)>>>>>>".to_owned(),
        stream("", "BT /F 9 Tf (PUBLIC) Tj ET /Pub#6cic Do"),
        stream("", "/Private Do /Pattern cs /P scn 0 0 9 9 re f /S gs /X /M BDC EMC BT /G 9 Tf (a) Tj ET"),
        "<</Public 10 0 R/Private 11 0 R>>".to_owned(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
        // A form with resources of its own, which it uses only in part.
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]/Resources<</XObject<</Deep 12 0 R/Other 11 0 R>>>>", "/Deep Do"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(SECRET form) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(PUBLIC deep) Tj"),
        "<</Type/Font/Subtype/Type3/FontBBox[0 0 1 1]/FontMatrix[1 0 0 1 0 0]/FirstChar 97/LastChar 97/Widths[1]/Encoding<</Differences[97/a]>>/CharProcs<</a 16 0 R>>>>".to_owned(),
        stream("/Type/Pattern/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 9 9]/XStep 9/YStep 9/Resources<<>>", "(SECRET pattern) Tj"),
        "<</Type/ExtGState/SMask<</S/Alpha/G 11 0 R>>>>".to_owned(),
        stream("", "1 0 d0 (SECRET glyph) Tj"),
    ]);
    assert_gone(
        &file,
        &[
            "SECRET note",
            "SECRET form",
            "SECRET pattern",
            "SECRET glyph",
        ],
    );
    for (way, result) in without_second(&file) {
        assert!(
            holds(&result, "PUBLIC deep"),
            "{way} keeps what the public form draws"
        );
    }
}

#[test]
fn a_form_without_resources_uses_those_of_its_page() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 600 800]/Resources<</XObject<</A 7 0 R/B 8 0 R/C 9 0 R>>>>>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".to_owned(),
        stream("", "/A Do"),
        stream("", "/C Do"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "/B Do"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(PUBLIC) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(SECRET) Tj"),
    ]);
    assert_gone(&file, &["SECRET"]);
}

#[test]
fn names_after_an_inline_image_still_count() {
    // The data of the image holds an end mark and open texts.
    let data = "xx EI (((( <<<< x".to_owned() + &"x".repeat(47);
    let file = |data: &str| {
        build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 600 800]/Resources<</XObject<</A 7 0 R/C 8 0 R>>>>>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".to_owned(),
        stream("", &format!("BI /W 8 /H 8 /BPC 8 /CS /G ID {data} EI /A Do")),
        stream("", "/C Do"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(PUBLIC) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(SECRET) Tj"),
    ])
    };
    assert_gone(&file(&data), &["SECRET"]);
    // It has less data than it says, and nobody knows where it ends.
    assert_refused(
        "extract-pages",
        json!({ "pages": "1" }),
        &file("xx EI (((( <<<< x"),
    );
}

#[test]
fn refuses_when_it_cannot_tell_what_a_page_uses() {
    let objects = |shared: &str, own: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            format!("<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 600 800]{shared}>>"),
            format!("<</Type/Page/Parent 2 0 R/Contents 5 0 R{own}>>"),
            format!("<</Type/Page/Parent 2 0 R/Contents 6 0 R{own}>>"),
            stream("/Filter/Unknown", "?"),
            stream("", "/C Do"),
            stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(HIDDEN) Tj"),
        ])
    };
    let resources = "/Resources<</XObject<</C 7 0 R>>>>";
    let file = objects(resources, "");
    for (name, options) in [
        ("extract-pages", json!({ "pages": "1" })),
        ("remove-pages", json!({ "pages": "2" })),
        ("split", json!({ "mode": "each" })),
    ] {
        assert_eq!(
            call(name, options, &[&file]).unwrap_err().status(),
            422,
            "{name}"
        );
    }
    // Nothing is left out here, so there is nothing to give away.
    assert!(call("reorder", json!({ "order": [2, 1] }), &[&file]).is_ok());
    assert!(call("merge", json!({}), &[&file, &file]).is_ok());
    // Each page has a list of its own, but both lead to the same drawing.
    let file = objects("", resources);
    let options = json!({ "pages": "1" });
    assert_eq!(
        call("extract-pages", options, &[&file])
            .unwrap_err()
            .status(),
        422
    );
    // And here the page shares nothing with the other.
    let file = objects("", "/Resources<</XObject<<>>>>");
    assert!(call("extract-pages", json!({ "pages": "1" }), &[&file]).is_ok());
}

#[test]
fn looks_of_annotations_and_private_data() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/PieceInfo<</App<</Private(SECRET app)>>>>/Threads[12 0 R]/Metadata 11 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R/Annots[7 0 R]/PieceInfo<</App<</Private(SECRET piece)>>>>/B[13 0 R]>>"),
        format!("<<{LETTER}/Contents 6 0 R/Annots[9 0 R]/B[14 0 R]>>"),
        stream("", "(PUBLIC) Tj"),
        stream("", "(SECRET text) Tj"),
        "<</Type/Annot/Subtype/Stamp/Rect[0 0 9 9]/P 3 0 R/AP<</N 8 0 R>>/Dest[4 0 R/Fit]>>".to_owned(),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]/Resources<</XObject<</Unused 10 0 R>>>>", "0 0 9 9 re f"),
        "<</Type/Annot/Subtype/Text/Rect[0 0 9 9]/P 4 0 R/Contents(SECRET comment)/AP<</N 10 0 R>>>>".to_owned(),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(SECRET look) Tj"),
        stream("/Type/Metadata/Subtype/XML", "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/'><xmp:Thumbnails>SECRET thumbnail</xmp:Thumbnails><kept/></rdf:Description></x:xmpmeta>"),
        "<</F 13 0 R/I<</Title(SECRET story)>>>>".to_owned(),
        "<</T 12 0 R/N 14 0 R/V 14 0 R/P 3 0 R/R[0 0 9 9]>>".to_owned(),
        "<</T 12 0 R/N 13 0 R/V 13 0 R/P 4 0 R/R[0 0 9 9]>>".to_owned(),
    ]);
    assert_gone(
        &file,
        &[
            "SECRET app",
            "SECRET piece",
            "SECRET text",
            "SECRET comment",
            "SECRET look",
            "SECRET thumbnail",
            "SECRET story",
        ],
    );
}

#[test]
fn outlines_and_named_places() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/Outlines 7 0 R/Names<</Dests 12 0 R>>/Dests<</SECRETold[4 0 R/Fit]/old[3 0 R/Fit]>>>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R>>"),
        format!("<<{LETTER}/Contents 6 0 R>>"),
        stream("", "(PUBLIC) Tj"),
        stream("", "(SECRET text) Tj"),
        "<</Type/Outlines/First 8 0 R/Last 11 0 R/Count 4>>".to_owned(),
        "<</Title(First)/Parent 7 0 R/Next 9 0 R/Dest[3 0 R/Fit]>>".to_owned(),
        // It leads to the second page, but has an entry inside that does not.
        "<</Title(SECRET chapter)/Parent 7 0 R/Prev 8 0 R/Next 11 0 R/A<</S/GoTo/D(SECRETnamed)>>/First 10 0 R/Last 10 0 R/Count 1>>".to_owned(),
        "<</Title(Inside)/Parent 9 0 R/Dest/old>>".to_owned(),
        "<</Title(SECRET last)/Parent 7 0 R/Prev 9 0 R/Dest/SECRETold>>".to_owned(),
        "<</Kids[13 0 R]>>".to_owned(),
        "<</Limits[(SECRETnamed)(z)]/Names[(SECRETnamed)<</D[4 0 R/Fit]>>(z)[3 0 R/Fit]]>>".to_owned(),
    ]);
    assert_gone(
        &file,
        &[
            "SECRET chapter",
            "SECRET last",
            "SECRETnamed",
            "SECRETold",
            "SECRET text",
        ],
    );

    let doc = load(&pdf("remove-pages", json!({ "pages": "2" }), &file));
    let outlines = get(&doc, doc.catalog().unwrap(), "Outlines")
        .as_dict()
        .unwrap();
    let mut titles = Vec::new();
    let mut at = outlines.get(b"First").unwrap().as_reference().ok();
    while let Some(id) = at {
        let item = doc.get_dictionary(id).unwrap();
        titles.push(
            String::from_utf8_lossy(item.get(b"Title").unwrap().as_str().unwrap()).into_owned(),
        );
        at = item.get(b"Next").and_then(lopdf::Object::as_reference).ok();
    }
    assert_eq!(titles, ["First", "Inside"]);
    assert_eq!(outlines.get(b"Count").unwrap().as_i64().unwrap(), 2);
}

#[test]
fn structure_that_spans_pages() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/MarkInfo<</Marked true>>>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R/StructParents 0>>"),
        format!("<<{LETTER}/Contents 6 0 R/StructParents 1>>"),
        stream("", "/P<</MCID 0>>BDC (PUBLIC) Tj EMC"),
        stream("", "/P<</MCID 0>>BDC (SECRET text) Tj EMC"),
        "<</Type/StructTreeRoot/K 8 0 R/IDTree<</Names[(SECRETid) 10 0 R]>>/ParentTree<</Nums[0[9 0 R]1[10 0 R]]>>>>".to_owned(),
        "<</Type/StructElem/S/Sect/P 7 0 R/K[9 0 R 10 0 R 11 0 R]/ActualText(PUBLIC and SECRET actual)/Alt(SECRET alt)/T(SECRET title)>>".to_owned(),
        "<</Type/StructElem/S/P/P 8 0 R/Pg 3 0 R/K 0/ActualText(kept text)>>".to_owned(),
        "<</Type/StructElem/S/P/P 8 0 R/Pg 4 0 R/K 0/ID(SECRETid)/ActualText(SECRET own)>>".to_owned(),
        // The page is that of the content, and an element is written inside its parent.
        "<</Type/StructElem/S/Div/P 8 0 R/K[<</Type/StructElem/S/Span/P 11 0 R/Alt(SECRET inner)/K<</Type/MCR/Pg 4 0 R/MCID 1>>>>]>>".to_owned(),
    ]);
    assert_gone(
        &file,
        &[
            "SECRET actual",
            "SECRET alt",
            "SECRET title",
            "SECRET own",
            "SECRETid",
            "SECRET inner",
            "SECRET text",
        ],
    );
    let result = pdf("remove-pages", json!({ "pages": "2" }), &file);
    assert!(holds(&result, "kept text"));
}

#[test]
fn forms_with_xfa_and_fields_of_other_pages() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/AcroForm 7 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R/Annots[9 0 R]>>"),
        // The third widget says it is on this page, but the page does not list it.
        format!("<<{LETTER}/Contents 6 0 R/Annots 13 0 R>>"),
        stream("", "(PUBLIC) Tj"),
        stream("", "(SECRET text) Tj"),
        "<</Fields 14 0 R/XFA[(datasets) 12 0 R]/DR<</Font<</Helv 15 0 R/Own 16 0 R>>>>/DA(/Helv 0 Tf)>>".to_owned(),
        "<</T(group)/Kids 17 0 R>>".to_owned(),
        "<</Type/Annot/Subtype/Widget/FT/Tx/T(one)/V(kept value)/Parent 8 0 R/P 3 0 R/Rect[0 0 90 20]>>".to_owned(),
        "<</Type/Annot/Subtype/Widget/FT/Tx/T(two)/V(SECRET value)/Parent 8 0 R/P 4 0 R/Rect[0 0 90 20]>>".to_owned(),
        "<</Type/Annot/Subtype/Widget/FT/Tx/T(three)/V(SECRET stray)/DA(/Own 9 Tf)/Parent 8 0 R/P 4 0 R/Rect[0 0 90 20]>>".to_owned(),
        stream("", "<data>SECRET xfa</data>"),
        "[10 0 R]".to_owned(),
        "[8 0 R]".to_owned(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
        "<</Type/Font/Subtype/Type1/BaseFont/SECRETfont>>".to_owned(),
        "[9 0 R 10 0 R 11 0 R]".to_owned(),
    ]);
    assert_gone(
        &file,
        &[
            "SECRET value",
            "SECRET stray",
            "SECRET xfa",
            "SECRET text",
            "SECRETfont",
        ],
    );
    for (way, result) in without_second(&file) {
        let names = common_fields(&result);
        assert_eq!(names, ["group.one"], "{way}");
        assert!(holds(&result, "kept value"), "{way}");
    }
}

fn common_fields(file: &[u8]) -> Vec<String> {
    match call("forms-extract", json!({}), &[file]).unwrap() {
        pdf_tools::operations::Output::Fields(fields) => {
            fields.into_iter().map(|field| field.name).collect()
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn layers_of_other_pages() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[7 0 R 8 0 R]/D<</Order[(SECRET group)[8 0 R]7 0 R]/OFF[8 0 R]>>>>>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/Resources<</Properties<</A 7 0 R/B 8 0 R>>>>>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R>>"),
        format!("<<{LETTER}/Contents 6 0 R>>"),
        stream("", "/OC /A BDC (PUBLIC) Tj EMC"),
        stream("", "/OC /B BDC (SECRET text) Tj EMC"),
        "<</Type/OCG/Name(shown)>>".to_owned(),
        "<</Type/OCG/Name(SECRET layer)>>".to_owned(),
    ]);
    assert_gone(&file, &["SECRET layer", "SECRET group", "SECRET text"]);
}

#[test]
fn pages_that_the_tree_no_longer_has() {
    // An older program took the page out of the tree only. A link still leads to it.
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R/Annots[7 0 R]>>"),
        format!("<<{LETTER}/Contents 6 0 R>>"),
        stream("", "(PUBLIC) Tj"),
        stream("", "(SECRET text) Tj"),
        "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/Dest[8 0 R/Fit]>>".to_owned(),
        format!("<<{LETTER}/Contents 9 0 R>>"),
        stream("", "(SECRET orphan) Tj"),
    ]);
    assert_gone(&file, &["SECRET orphan"]);
    for (name, options) in [
        ("reorder", json!({ "order": [2, 1] })),
        ("merge", json!({})),
    ] {
        assert!(
            !holds(&pdf(name, options, &file), "SECRET orphan"),
            "{name}"
        );
    }
}

#[test]
fn a_page_that_cannot_be_read_does_not_move_the_others() {
    let kids = |kids: &str, third: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            format!("<</Type/Pages/Count 3/Kids[{kids}]>>"),
            format!("<<{LETTER}/Contents 6 0 R>>"),
            third.to_owned(),
            format!("<<{LETTER}/Contents 7 0 R>>"),
            stream("", "(PUBLIC) Tj"),
            stream("", "(SECRET third) Tj"),
        ])
    };
    let page = format!("<<{LETTER}>>");
    for (kids, damaged) in [
        (kids("3 0 R 99 0 R 5 0 R", &page), "missing"),
        (kids("3 0 R 4 0 R 5 0 R", "(no page)"), "of another kind"),
        (kids("3 0 R 4 0 R 5 0 R", "null"), "null"),
        (kids("3 0 R 4 0 R 5 0 R", "<</Type/Font>>"), "a font"),
        (
            kids("3 0 R 4 0 R 5 0 R", "<</Type/Pages/Count 1>>"),
            "without its list",
        ),
        (kids("3 0 R 2 0 R 5 0 R", &page), "a circle"),
        (kids("3 0 R null 5 0 R", &page), "nothing"),
    ] {
        for (name, options) in [
            ("extract-pages", json!({ "pages": "2" })),
            ("remove-pages", json!({ "pages": "3" })),
            ("rotate", json!({ "angle": 90, "pages": "2" })),
        ] {
            let refused = call(name, options, &[&kids]);
            assert_eq!(
                refused.unwrap_err().code(),
                "INVALID_PDF",
                "{name}, a page that is {damaged}"
            );
        }
    }
    let good = kids("3 0 R 4 0 R 5 0 R", &page);
    let doc = load(&pdf("extract-pages", json!({ "pages": "3" }), &good));
    assert!(content(&doc, pages(&doc)[0]).contains("SECRET third"));
}

/// Two pages that share a list with the drawings A, which says PUBLIC, and B, which says SECRET.
/// The first page draws what `content` says, with `more` objects from number 9 on.
fn sharing(content: &str, resources: &str, more: &[String]) -> Vec<u8> {
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!(
            "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 600 800]/Resources<</XObject<</A 7 0 R/B 8 0 R>>{resources}>>>>"
        ),
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".to_owned(),
        content.to_owned(),
        stream("", "/B Do"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(PUBLIC) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(SECRET) Tj"),
    ];
    objects.extend(more.iter().cloned());
    build(&objects)
}

#[test]
fn the_check_itself_sees_every_way_to_write_a_word() {
    for part in [
        stream("", "(SECRET) Tj"),
        stream("", "[(SE) -20 (CR) 3 (ET)] TJ"),
        stream("", "(S\\105CR\\\nET) Tj"),
        stream("", "<53 45 43 52 45 54> Tj"),
        stream("", "<FEFF005300450043005200450054> Tj"),
        stream("/Filter/ASCIIHexDecode", "2853454352455429>"),
        stream("/Filter 2 0 R", "2853454352455429>"),
        stream("/Filter/RunLengthDecode", "\u{5}SECRET\u{0}!"),
        "<</Name/S#45CRET>>".to_owned(),
    ] {
        let file = build(&[
            "<</Type/Catalog>>".to_owned(),
            "/ASCIIHexDecode".to_owned(),
            part.clone(),
        ]);
        assert!(holds(&file, "SECRET"), "{part}");
        assert!(!holds(&file, "SECRETX"), "{part}");
    }
}

#[test]
fn names_that_only_look_like_a_use() {
    for content in [
        // Review 1A: a comment after an image in the drawing.
        "/A Do BI /W 1 /H 1 /BPC 8 /CS /G ID x EI\n% /B",
        "/A Do BI /W 1 /H 1 /BPC 8 /CS /G ID x EI\n(/B) Tj /B gs /B 9 Tf",
        // The data looks like an end mark and a use.
        "/A Do BI /W 9 /H 1 /BPC 8 /CS /G ID EI /B Do\nEI",
        "/A Do BI /W 9 /H 9 /F /AHx ID 00 >EI % /B",
    ] {
        assert_gone(&sharing(&stream("", content), "", &[]), &["SECRET"]);
    }
    // Where the data ends cannot be told. In the first, all twenty bytes from x on are data.
    for content in [
        "/A Do BI /W 20 /H 1 /BPC 8 /CS /C1 ID x EI ?? /B Do \nEI Q",
        "/A Do BI /W 9 /H 9 /F /CCF ID x EI /A Do",
    ] {
        let file = sharing(&stream("", content), "/ColorSpace<</C1/DeviceGray>>", &[]);
        assert_refused("extract-pages", json!({ "pages": "1" }), &file);
    }
}

/// Review 1D: what a page needs is found by other ways than a name in its content, too.
#[test]
fn fonts_and_masks_of_a_graphics_state() {
    let glyphs = "<</Type/Font/Subtype/Type3/FontBBox[0 0 1 1]/FontMatrix[1 0 0 1 0 0]/FirstChar 97/LastChar 97/Widths[1]/Encoding<</Differences[97/a]>>/CharProcs<</a 10 0 R>>>>";
    for (state, more) in [
        (
            "<</Font[9 0 R 50]>>",
            vec![glyphs.to_owned(), stream("", "1 0 d0 /A Do")],
        ),
        (
            "<</SMask<</S/Alpha/G 9 0 R>>>>",
            vec![stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "/A Do")],
        ),
    ] {
        let file = sharing(
            &stream("", "BT /S gs (a) Tj ET"),
            &format!("/ExtGState<</S{state}>>"),
            &more,
        );
        assert_gone(&file, &["SECRET"]);
    }
}

/// Review 1E: a filter that is an object of its own, and its parameters.
#[test]
fn filters_that_are_references() {
    let hex: String = "/A Do"
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat();
    let content = stream("/Filter 9 0 R", &format!("{hex}>"));
    assert_gone(
        &sharing(&content, "", &["/ASCIIHexDecode".to_owned()]),
        &["SECRET"],
    );
    let content = stream("/Filter[9 0 R]", &format!("{hex}>"));
    assert_gone(&sharing(&content, "", &["/AHx".to_owned()]), &["SECRET"]);

    // Rows of five bytes, each after a byte that says it is added to the row above.
    let rows = [2, b'/', b'A', b' ', b'D', b'o', 2, 0, 0, 0, 0, 0];
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
    std::io::Write::write_all(&mut packer, &rows).unwrap();
    let hex: String = packer
        .finish()
        .unwrap()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat();
    for parameters in [
        "9 0 R",
        "[null 9 0 R]",
        "[null<</Predictor 12/Columns 10 0 R>>]",
    ] {
        let content = stream(
            &format!("/Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms {parameters}"),
            &format!("{hex}>"),
        );
        let more = [
            "<</Predictor 12/Columns 10 0 R>>".to_owned(),
            "5".to_owned(),
        ];
        assert_gone(&sharing(&content, "", &more), &["SECRET"]);
    }
    for filter in ["42", "[42]", "[/ASCIIHexDecode 42]"] {
        let content = stream(&format!("/Filter {filter}"), "/A Do");
        let file = sharing(&content, "", &[]);
        assert_refused("extract-pages", json!({ "pages": "1" }), &file);
    }
    // One that is none.
    let content = stream("/Filter 9 0 R", "/A Do");
    for filter in ["42", "[42]", "/Unknown"] {
        assert_refused(
            "extract-pages",
            json!({ "pages": "1" }),
            &sharing(&content, "", &[filter.to_owned()]),
        );
    }
}

/// Review 1B: the look of a field draws something from the list of the form, which has a list, too.
#[test]
fn resources_of_the_form() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[7 0 R]/DR<</XObject<</Badge 9 0 R/Inner 12 0 R/Other 11 0 R>>>>>>>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R/Annots[7 0 R]>>"),
        format!("<<{LETTER}/Contents 6 0 R/Resources<</XObject<</P 11 0 R>>>>>>"),
        stream("", "(PUBLIC) Tj"),
        stream("", "/P Do"),
        "<</Type/Annot/Subtype/Widget/FT/Tx/T(f)/Rect[0 0 90 20]/P 3 0 R/AP<</N 8 0 R>>>>".to_owned(),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 90 20]", "/Badge Do"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]/Resources<</XObject<</Public 10 0 R/Private 11 0 R>>>>", "/Public Do"),
        // Without a list of its own it uses that of the form.
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(a badge) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(SECRET) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(inner) Tj"),
    ]);
    assert_gone(&file, &["SECRET"]);
    for (way, result) in without_second(&file) {
        assert!(holds(&result, "a badge"), "{way}");
    }
}

/// Review 2: a tree that says something else about itself than it is.
#[test]
fn page_trees_that_contradict_themselves() {
    let tree = |count: &str, middle: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            format!("<</Type/Pages{count}/Kids[3 0 R 4 0 R 5 0 R]/MediaBox[0 0 90 90]>>"),
            "<</Type/Page/Parent 2 0 R>>".to_owned(),
            middle.to_owned(),
            "<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".to_owned(),
            stream("", "(SECRET) Tj"),
        ])
    };
    let good = "<</Type/Page/Parent 2 0 R>>";
    assert!(call("rotate", json!({ "angle": 90 }), &[&tree("/Count 3", good)]).is_ok());
    let empty = "<</Type/Pages/Parent 2 0 R/Count 0/Kids[]>>";
    assert!(
        call(
            "rotate",
            json!({ "angle": 90 }),
            &[&tree("/Count 2", empty)]
        )
        .is_ok()
    );
    for (count, middle) in [
        ("/Count 3", "<</Type/Pages/Parent 2 0 R/Count 1/Kids[]>>"),
        ("/Count 3", "<</Type/Pages/Parent 2 0 R/Count 1>>"),
        ("/Count 4", good),
        ("", good),
        ("/Count 3", "<</Parent 2 0 R>>"),
        ("/Count 3", "<</Type/Page/Parent 4 0 R>>"),
        ("/Count 3", "<</Type/Page/Parent 5 0 R>>"),
        ("/Count 3", "<</Type/Page>>"),
    ] {
        for (name, options) in [
            ("extract-pages", json!({ "pages": "2" })),
            ("rotate", json!({ "angle": 90 })),
        ] {
            assert_refused(name, options, &tree(count, middle));
        }
    }
}

/// Review 12: the number of marked content, and names of places, by a reference.
#[test]
fn structure_and_links_by_reference() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/OpenAction 13 0 R/Names<</Dests<</Names[(SECRETchapter)[4 0 R/Fit]]>>>>>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_owned(),
        format!("<<{LETTER}/Contents 5 0 R/Annots[11 0 R 12 0 R<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/Dest(SECRETchapter)>>]>>"),
        format!("<<{LETTER}/Contents 6 0 R>>"),
        stream("", "(PUBLIC) Tj"),
        stream("", "(SECRET text) Tj"),
        "<</Type/StructTreeRoot/K[8 0 R]>>".to_owned(),
        "<</Type/StructElem/S/P/Pg 4 0 R/K 9 0 R/ActualText(SECRET actual)>>".to_owned(),
        "0".to_owned(),
        "[9 0 R]".to_owned(),
        "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/Dest(SECRETchapter)>>".to_owned(),
        "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/A<</S/GoTo/D(SECRETchapter)/Next<</S/URI/URI(https://example.com)>>>>>>".to_owned(),
        "<</S/GoTo/D(SECRETchapter)>>".to_owned(),
    ]);
    assert_gone(&file, &["SECRET actual", "SECRETchapter", "SECRET text"]);
    // What comes after a link to the page still happens.
    let rest = pdf("remove-pages", json!({ "pages": "2" }), &file);
    assert!(holds(&rest, "https://example.com"));
}
