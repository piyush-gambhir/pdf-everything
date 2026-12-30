//! What a form shows is what it holds, and nothing older stays in the file.

mod common;

use std::time::{Duration, Instant};

use common::{assert_refused, build, call, get, holds, load, pages, pdf, pdfs, stream};
use pdf_tools::operations::Output;
use pdf_tools::{FieldInfo, FieldValue};
use serde_json::json;

const FONT: &str = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>";

fn look(text: &str) -> String {
    stream(
        "/Type/XObject/Subtype/Form/BBox[0 0 90 20]/Resources<</Font<</Helv 5 0 R>>>>",
        &format!("/Tx BMC q BT /Helv 9 Tf 2 5 Td ({text}) Tj ET Q EMC"),
    )
}

/// One page with one field, object 6, whose look is object 7.
fn form(more: &str, field: &str, looks: &[String]) -> Vec<u8> {
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R/AcroForm 4 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Annots[6 0 R]>>".to_owned(),
        format!("<</Fields[6 0 R]/DR<</Font<</Helv 5 0 R>>>>/DA(/Helv 9 Tf 0 g){more}>>"),
        FONT.to_owned(),
        format!("<</Type/Annot/Subtype/Widget/Rect[10 10 100 30]/P 3 0 R/T(f){field}>>"),
    ];
    objects.extend(looks.iter().cloned());
    build(&objects)
}

fn fields(file: &[u8]) -> Vec<FieldInfo> {
    match call("forms-extract", json!({}), &[file]).unwrap() {
        Output::Fields(fields) => fields,
        other => panic!("{other:?}"),
    }
}

#[allow(clippy::needless_pass_by_value)] // shorter to call with json!
fn fill(value: serde_json::Value, flatten: bool, file: &[u8]) -> Vec<u8> {
    pdf(
        "forms-fill",
        json!({ "fields": { "f": value }, "flatten": flatten }),
        file,
    )
}

#[test]
fn a_look_that_is_older_than_the_value() {
    for (more, name) in [("/NeedAppearances true", "said so"), ("", "not said")] {
        let file = form(more, "/FT/Tx/V(10000)/AP<</N 7 0 R>>", &[look("100")]);
        for result in [
            pdf("forms-flatten", json!({}), &file),
            pdf(
                "forms-fill",
                json!({ "fields": {}, "flatten": true }),
                &file,
            ),
        ] {
            assert!(holds(&result, "10000"), "{name}");
            assert!(!holds(&result, "(100) Tj"), "{name}");
        }
        // It was not asked for, and stays a field.
        let filled = pdf("forms-fill", json!({ "fields": {} }), &file);
        assert!(holds(&filled, "(100) Tj"), "{name}");
    }
}

#[test]
fn a_look_that_is_right_stays_as_it_is() {
    let action = "/AA<</F<</S/JavaScript/JS(AFNumber_Format)>>>>";
    for (value, shown, stays) in [
        ("Ada Lovelace", "Ada Lovelace", true),
        ("", "", true),
        // How a script writes a number cannot be checked.
        ("1234.5", "$1,234.50", false),
        ("EUR 100", "USD 100", false),
    ] {
        let field = format!("/FT/Tx/V({value})/AP<</N 7 0 R>>{action}");
        let file = form("", &field, &[look(shown)]);
        let result = pdf("forms-flatten", json!({}), &file);
        assert_eq!(
            holds(&result, &format!("2 5 Td ({shown}) Tj")),
            stays,
            "{shown}"
        );
    }
}

#[test]
fn ticks_and_radios_show_their_value() {
    let on = stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(TICKED) Tj");
    let off = stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(EMPTY) Tj");
    for (value, state, shown, not) in [
        ("/V/Yes", "/AS/Off", "TICKED", "EMPTY"),
        ("/V/Off", "/AS/Yes", "EMPTY", "TICKED"),
        ("", "/AS/Yes", "EMPTY", "TICKED"),
        ("/V/Yes", "", "TICKED", "EMPTY"),
    ] {
        let field = format!("/FT/Btn{value}{state}/AP<</N<</Yes 7 0 R/Off 8 0 R>>>>");
        let file = form("", &field, &[on.clone(), off.clone()]);
        let result = pdf("forms-flatten", json!({}), &file);
        assert!(holds(&result, shown), "{value} {state}");
        assert!(!holds(&result, not), "{value} {state}");
        // The same when it is filled.
        let live = load(&fill(json!(shown == "TICKED"), false, &file));
        let widget = live.get_page_annotations(pages(&live)[0]).unwrap()[0];
        let expected: &[u8] = if shown == "TICKED" { b"Yes" } else { b"Off" };
        assert_eq!(
            get(&live, widget, "AS").as_name().unwrap(),
            expected,
            "{value} {state}"
        );
    }
    // A value that no button stands for cannot be shown.
    let file = form(
        "",
        "/FT/Btn/V/Other/AS/Yes/AP<</N<</Yes 7 0 R/Off 8 0 R>>>>",
        &[on, off],
    );
    assert_eq!(
        call("forms-flatten", json!({}), &[&file])
            .unwrap_err()
            .status(),
        422
    );
}

/// Three buttons of one group on three pages. The choices have names of their own.
fn radios(value: &str) -> Vec<u8> {
    let page = |annotation: u8| {
        format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Annots[{annotation} 0 R]>>")
    };
    let button = |page: u8, state: u8| {
        format!(
            "<</Type/Annot/Subtype/Widget/Parent 6 0 R/P {page} 0 R/Rect[0 0 9 9]/AS/Off/AP<</N<</{state} 10 0 R/Off 10 0 R>>>>>>"
        )
    };
    build(&[
        "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[6 0 R]>>>>".to_owned(),
        "<</Type/Pages/Count 3/Kids[3 0 R 4 0 R 5 0 R]>>".to_owned(),
        page(7),
        page(8),
        page(9),
        format!("<</FT/Btn/Ff 32768/T(consent)/Kids 11 0 R/Opt 12 0 R{value}>>"),
        button(3, 0),
        button(4, 1),
        button(5, 2),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "0 0 9 9 re f"),
        "[7 0 R 8 0 R 9 0 R]".to_owned(),
        "[(yes)(no)(later)]".to_owned(),
    ])
}

#[test]
fn a_radio_button_keeps_its_meaning_when_others_leave() {
    let choice = |file: &[u8]| {
        let field = fields(file).remove(0);
        (field.value, field.options.unwrap())
    };
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let file = radios("/V/1/DV/0");
    let parts = pdfs("split", json!({ "mode": "each" }), &file);
    assert_eq!(
        choice(&parts[0]),
        (FieldValue::None, vec!["yes".to_owned()])
    );
    assert_eq!(choice(&parts[1]), (text("no"), vec!["no".to_owned()]));
    assert_eq!(
        choice(&parts[2]),
        (FieldValue::None, vec!["later".to_owned()])
    );

    let rest = pdf("remove-pages", json!({ "pages": "2" }), &file);
    assert_eq!(
        choice(&rest),
        (FieldValue::None, vec!["yes".to_owned(), "later".to_owned()])
    );
    let filled = pdf(
        "forms-fill",
        json!({ "fields": { "consent": "later" } }),
        &rest,
    );
    assert_eq!(choice(&filled).0, text("later"));
    let doc = load(&filled);
    let shown: Vec<_> = pages(&doc)
        .iter()
        .map(|page| {
            get(&doc, doc.get_page_annotations(*page).unwrap()[0], "AS")
                .as_name()
                .unwrap()
                .to_vec()
        })
        .collect();
    assert_eq!(shown, [b"Off".to_vec(), b"2".to_vec()]);
}

#[test]
fn a_choice_stores_its_value_and_shows_its_label() {
    let options = "/Opt[[(A)(B)][(B)(C)][(US)(United States)]]";
    let file = form("", &format!("/FT/Ch/Ff 131072{options}"), &[]);
    for (chosen, stored) in [
        ("B", "A"),
        ("C", "B"),
        ("United States", "US"),
        ("US", "US"),
    ] {
        let result = fill(json!(chosen), false, &file);
        let doc = load(&result);
        let page = pages(&doc)[0];
        let widget = doc.get_page_annotations(page).unwrap()[0];
        assert_eq!(
            get(&doc, widget, "V").as_str().unwrap(),
            stored.as_bytes(),
            "{chosen}"
        );
        let label = if chosen == "US" {
            "United States"
        } else {
            chosen
        };
        let hex: String = label
            .bytes()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .concat();
        assert!(holds(&result, &format!("<{hex}> Tj")), "{chosen} is shown");
        assert_eq!(fields(&result)[0].value, FieldValue::Text(label.to_owned()));
        assert!(holds(
            &fill(json!(chosen), true, &file),
            &format!("<{hex}> Tj")
        ));
    }

    // A list marks what is chosen, also when it arrives without a look.
    let bar = "0.6 0.7568627450980392 0.8549019607843137 rg";
    let file = form("", &format!("/FT/Ch/V(US){options}"), &[]);
    assert!(holds(&pdf("forms-flatten", json!({}), &file), bar));
    let result = fill(json!(["C", "B"]), false, &file);
    let doc = load(&result);
    let widget = doc.get_page_annotations(pages(&doc)[0]).unwrap()[0];
    let stored: Vec<_> = get(&doc, widget, "V")
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_vec())
        .collect();
    assert_eq!(stored, [b"B".to_vec(), b"A".to_vec()]);
    let places: Vec<_> = get(&doc, widget, "I")
        .as_array()
        .unwrap()
        .iter()
        .map(|at| at.as_i64().unwrap())
        .collect();
    assert_eq!(places, [0, 1]);
    assert_eq!(
        fields(&result)[0].value,
        FieldValue::Chosen(vec!["C".to_owned(), "B".to_owned()])
    );
}

#[test]
fn old_and_hidden_values_leave_the_file() {
    let field = "/FT/Tx/V(SECRET value)/RV(<p>SECRET rich</p>)/AP<</N 7 0 R/D 8 0 R>>";
    let xfa = "/XFA[(datasets) 9 0 R]";
    let looks = [
        look("SECRET look"),
        look("SECRET pressed"),
        stream("", "SECRET xfa"),
    ];
    let words = [
        "SECRET value",
        "SECRET rich",
        "SECRET look",
        "SECRET pressed",
        "SECRET xfa",
    ];
    let file = form(xfa, field, &looks);
    let hidden = form(xfa, &format!("/F 2{field}"), &looks);
    for (name, result) in [
        ("fill", fill(json!("new"), false, &file)),
        ("fill and flatten", fill(json!("new"), true, &file)),
        ("empty", fill(json!(""), false, &file)),
        ("flatten hidden", pdf("forms-flatten", json!({}), &hidden)),
    ] {
        for word in words {
            assert!(holds(&file, word));
            assert!(!holds(&result, word), "{name} keeps {word}");
        }
    }
}

#[test]
fn passwords_are_not_stored() {
    let file = form(
        "",
        "/FT/Tx/Ff 8192/V(SECRET word)/AP<</N 7 0 R>>",
        &[look("****")],
    );
    let refused = call(
        "forms-fill",
        json!({ "fields": { "f": "hunter2" } }),
        &[&file],
    );
    assert_eq!(refused.unwrap_err().status(), 400);
    for result in [
        pdf("forms-fill", json!({ "fields": {} }), &file),
        pdf("forms-flatten", json!({}), &file),
    ] {
        assert!(!holds(&result, "SECRET word"));
    }
}

#[test]
fn errors_do_not_repeat_values_or_choices() {
    let radio = radios("");
    let list = form("", "/FT/Ch/Opt[(Private choice)]", &[]);
    let short = form("", "/FT/Tx/MaxLen 4", &[]);
    for (file, fields) in [
        (&radio, json!({ "consent": "My answer" })),
        (&list, json!({ "f": ["My answer"] })),
        (&short, json!({ "f": "My answer" })),
    ] {
        let error = call("forms-fill", json!({ "fields": fields }), &[file]).unwrap_err();
        assert_eq!(error.status(), 400);
        let message = error.to_string();
        for word in ["My answer", "Private choice", "later"] {
            assert!(!message.contains(word), "{message}");
        }
        assert!(
            message.contains(if file == &radio {
                "consent"
            } else {
                "fields.f"
            }),
            "{message}"
        );
    }
}

#[test]
fn many_fields_take_no_longer_than_their_number() {
    let count = 20_000;
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R/AcroForm 4 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
    ];
    let list: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", index + 5))
        .collect();
    let list = list.join(" ");
    objects.push(format!(
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Annots[{list}]>>"
    ));
    objects.push(format!("<</Fields[{list}]>>"));
    let mut values = serde_json::Map::new();
    for index in 0..count {
        objects.push(format!(
            "<</Type/Annot/Subtype/Widget/FT/Tx/T(f{index})/Rect[0 0 90 20]>>"
        ));
        values.insert(format!("f{index}"), json!("x"));
    }
    let file = build(&objects);
    let began = Instant::now();
    let result = pdf(
        "forms-fill",
        json!({ "fields": values, "flatten": true }),
        &file,
    );
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(fields(&result), [] as [pdf_tools::FieldInfo; 0]);
}

fn hex(text: &str) -> String {
    let digits: Vec<String> = text.bytes().map(|byte| format!("{byte:02X}")).collect();
    format!("<{}> Tj", digits.concat())
}

/// Review 7A: looks that say the value but do not show it, or show more.
#[test]
fn a_look_that_only_seems_right() {
    let look = |content: &str| {
        stream(
            "/Type/XObject/Subtype/Form/BBox[0 0 90 20]/Resources<</Font<</Helv 5 0 R>>/XObject<</X 8 0 R>>/ExtGState<</G<</ca 0>>>>>>",
            content,
        )
    };
    let shows = |more: &str, content: &str| {
        let badge = stream(
            "/Type/XObject/Subtype/Form/BBox[0 0 90 20]",
            "1 g 0 0 90 20 re f",
        );
        let field = "/FT/Tx/V(10000)/AP<</N 7 0 R>>";
        let file = form(more, field, &[look(content), badge]);
        let result = pdf("forms-flatten", json!({}), &file);
        // It is drawn anew when it has the value in the way this program writes it.
        let is_new = holds(&result, &hex("10000"));
        assert!(is_new || holds(&result, content), "{content}");
        !is_new
    };
    let plain = "/Tx BMC q 1 1 88 18 re W n BT 0 g /Helv 9 Tf 2 5 Td (10000) Tj ET Q EMC";
    assert!(shows("", plain));
    assert!(!shows("/NeedAppearances true", plain));
    for content in [
        "BT /F 9 Tf 2 5 Td [(100) -12000 (00)] TJ ET",
        "BT /Helv 9 Tf 2 5 Td [(100) -12000 (00)] TJ ET",
        "BT /Helv 9 Tf 2 5 Td (100) Tj (00) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (9) Tj 9 0 Td (10000) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (100) Tj 3 Tr (00) Tj ET",
        "BT /Helv 9 Tf 70 5 Td (10000) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (100) Tj 1 g (00) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (100) Tj 0.1 0 0 0.1 2 5 Tm (00) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (100) Tj 200 0 Td (00) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (100) Tj 0 90 Td (00) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (10000) Tj ET 1 g 20 0 70 20 re f",
        "0 0 18 20 re W n BT /Helv 9 Tf 2 5 Td (10000) Tj ET",
        "BT /Helv 9 Tf 1 Tz 2 5 Td (10000) Tj ET",
    ] {
        assert!(!shows("", content), "{content}");
    }
    // Drawn anew these would lose a picture, so they are refused, and left alone when another
    // field is filled.
    for content in [
        "/X Do BT /Helv 9 Tf 2 5 Td (10000) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (10000) Tj ET /X Do",
        "/G gs BT /Helv 9 Tf 2 5 Td (10000) Tj ET",
        "BT /Helv 9 Tf 2 5 Td (10000) Tj ET 5 5 m 9 9 20 20 30 30 c S",
    ] {
        let badge = stream(
            "/Type/XObject/Subtype/Form/BBox[0 0 90 20]",
            "1 g 0 0 90 20 re f",
        );
        let file = form(
            "",
            "/FT/Tx/V(10000)/AP<</N 7 0 R>>",
            &[look(content), badge],
        );
        assert_refused("forms-flatten", json!({}), &file);
        assert!(holds(
            &pdf("forms-fill", json!({ "fields": {} }), &file),
            content
        ));
        assert!(holds(&fill(json!("new"), true, &file), &hex("new")));
    }
}

/// Review 7B: nothing is chosen, but the look marks a line.
#[test]
fn a_list_without_a_choice() {
    let marked = stream(
        "/Type/XObject/Subtype/Form/BBox[0 0 90 20]/Resources<</Font<</Helv 5 0 R>>>>",
        "0.6 0.75 0.85 rg 1 10 88 9 re f BT 0 g /Helv 9 Tf 2 11 Td (Accept) Tj 0 -9 Td (Decline) Tj ET",
    );
    let file = form(
        "",
        "/FT/Ch/Opt[(Accept)(Decline)]/AP<</N 7 0 R>>",
        &[marked],
    );
    let result = pdf("forms-flatten", json!({}), &file);
    assert!(holds(&result, &hex("Accept")));
    assert!(!holds(&result, " rg"));
}

/// Review 7C: what nobody sees needs no look, and what was not asked for does not stop the rest.
#[test]
fn fields_that_cannot_be_drawn() {
    let two = |flags: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R/AcroForm 4 0 R>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Annots[6 0 R 7 0 R]>>".to_owned(),
            "<</Fields[6 0 R 7 0 R]/DR<</Font<</Helv 5 0 R>>>>/DA(/Helv 9 Tf 0 g)>>".to_owned(),
            FONT.to_owned(),
            "<</Type/Annot/Subtype/Widget/Rect[10 10 100 30]/P 3 0 R/FT/Tx/T(f)>>".to_owned(),
            // A rocket.
            format!(
                "<</Type/Annot/Subtype/Widget/Rect[10 50 100 70]/P 3 0 R/FT/Tx/T(other){flags}/V<FEFFD83DDE80>/AP<</N 8 0 R>>>>"
            ),
            look("a rocket"),
        ])
    };
    let hidden = two("/F 2");
    assert!(holds(&fill(json!("new"), true, &hidden), &hex("new")));
    let result = pdf("forms-flatten", json!({}), &hidden);
    assert!(!holds(&result, "rocket"));
    // It keeps its look while it stays a field, but is not printed for good without its value.
    let shown = two("");
    let result = fill(json!("new"), false, &shown);
    assert!(holds(&result, &hex("new")) && holds(&result, "(a rocket) Tj"));
    assert_refused("forms-flatten", json!({}), &shown);
}

/// Two radio buttons on two pages with the same state, and what the field says.
fn twins(more: &str, first: &str, second: &str) -> Vec<u8> {
    let button = |page: u8, state: &str| {
        format!(
            "<</Type/Annot/Subtype/Widget/Parent 5 0 R/P {page} 0 R/Rect[0 0 9 9]/AS/{state}/AP<</N<</Yes 8 0 R/Off 9 0 R>>>>>>"
        )
    };
    build(&[
        "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[5 0 R]>>>>".to_owned(),
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Annots[6 0 R]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/Annots[7 0 R]>>".to_owned(),
        format!("<</FT/Btn/T(f)/Kids[6 0 R 7 0 R]/V/Yes{more}>>"),
        button(3, first),
        button(4, second),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(TICKED) Tj"),
        stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "(EMPTY) Tj"),
    ])
}

/// The state that each button shows, in the order of the pages.
fn states(file: &[u8]) -> Vec<String> {
    let doc = load(file);
    pages(&doc)
        .iter()
        .flat_map(|page| doc.get_page_annotations(*page).unwrap())
        .map(|widget| String::from_utf8_lossy(get(&doc, widget, "AS").as_name().unwrap()).into())
        .collect()
}

/// Review 8: buttons that share a state, and values that are texts.
#[test]
fn radio_buttons_that_are_hard_to_tell_apart() {
    let nothing = json!({ "fields": {} });
    let apart = "/Ff 32768/Opt[(first)(second)]";
    let file = twins(apart, "Off", "Yes");
    assert_eq!(states(&pdf("forms-fill", nothing, &file)), ["Off", "Yes"]);
    assert_eq!(
        fields(&file)[0].value,
        FieldValue::Text("second".to_owned())
    );
    let first = fill(json!("first"), false, &file);
    assert_eq!(states(&first), ["Yes", "Off"]);
    assert_eq!(
        fields(&first)[0].value,
        FieldValue::Text("first".to_owned())
    );
    // The chosen one leaves, and the other is not chosen for it.
    let rest = pdf("remove-pages", json!({ "pages": "2" }), &file);
    assert_eq!(states(&rest), ["Off"]);
    assert_eq!(fields(&rest)[0].value, FieldValue::None);
    for shown in ["Off", "Yes"] {
        let unclear = twins(apart, shown, shown);
        assert_refused("forms-flatten", json!({}), &unclear);
        assert_refused("forms-extract", json!({}), &unclear);
        assert_refused("remove-pages", json!({ "pages": "2" }), &unclear);
    }
    let unclear = twins(&format!("{apart}/DV/Yes"), "Off", "Yes");
    assert_refused("remove-pages", json!({ "pages": "2" }), &unclear);
    // These go on and off together.
    for more in ["/Ff 33587200", ""] {
        let file = twins(more, "Yes", "Off");
        assert_eq!(
            states(&fill(
                json!(if more.is_empty() {
                    json!(true)
                } else {
                    json!("Yes")
                }),
                false,
                &file
            )),
            ["Yes", "Yes"]
        );
        let parts = pdfs("split", json!({ "mode": "each" }), &file);
        assert_eq!(states(&parts[1]), ["Yes"], "{more}");
    }

    // A value and a default that are texts, and looks that agree with them after a split.
    let file = radios("/V(1)/DV(0)");
    let parts = pdfs("split", json!({ "mode": "each" }), &file);
    let shown: Vec<_> = parts.iter().map(|part| states(part).remove(0)).collect();
    assert_eq!(shown, ["Off", "1", "Off"]);
    for (part, (value, default)) in parts
        .iter()
        .zip([(false, true), (true, false), (false, false)])
    {
        let doc = load(part);
        let form = get(&doc, doc.catalog().unwrap(), "AcroForm")
            .as_dict()
            .unwrap();
        let field = get(&doc, form, "Fields").as_array().unwrap()[0]
            .as_reference()
            .unwrap();
        let field = doc.get_dictionary(field).unwrap();
        assert_eq!(get(&doc, field, "V").as_str().is_ok(), value);
        assert_eq!(field.has(b"DV"), default);
    }
}

/// Review 8: a dropdown on two pages has as many choices as places, and keeps them all.
#[test]
fn a_dropdown_keeps_its_choices() {
    let file = build(&[
        "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[5 0 R]>>>>",
        "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]/MediaBox[0 0 90 90]>>",
        "<</Type/Page/Parent 2 0 R/Annots[6 0 R]>>",
        "<</Type/Page/Parent 2 0 R/Annots[7 0 R]>>",
        "<</FT/Ch/Ff 131072/T(f)/Kids[6 0 R 7 0 R]/Opt[(Yes)(No)]/V(No)>>",
        "<</Type/Annot/Subtype/Widget/Parent 5 0 R/Rect[0 0 90 20]>>",
        "<</Type/Annot/Subtype/Widget/Parent 5 0 R/Rect[0 0 90 20]>>",
    ]);
    for result in [
        pdf("remove-pages", json!({ "pages": "2" }), &file),
        pdf("extract-pages", json!({ "pages": "1" }), &file),
    ] {
        let field = fields(&result).remove(0);
        assert_eq!(field.value, FieldValue::Text("No".to_owned()));
        assert_eq!(field.options.unwrap(), ["Yes", "No"]);
    }
}

/// Review 9: values that two choices share, places that say something else, and a list that is
/// longer than its box.
#[test]
fn choices_by_their_places() {
    let chosen = |file: &[u8]| match fields(file).remove(0).value {
        FieldValue::Chosen(chosen) => chosen,
        other => panic!("{other:?}"),
    };
    let same = "/FT/Ch/Ff 2097152/Opt[[(X)(First)][(X)(Second)][(Y)(Third)]]";
    let file = form("", &format!("{same}/V[(X)(X)]/I[0 1]"), &[]);
    assert_eq!(chosen(&file), ["First", "Second"]);
    let bar = "0.6 0.7568627450980392 0.8549019607843137 rg";
    let bars = |file: &[u8]| {
        common::contents(file)
            .iter()
            .map(|part| String::from_utf8_lossy(part).matches(bar).count())
            .max()
            .unwrap()
    };
    let auto = form("", &format!("{same}/DA(/Helv 0 Tf)/V[(X)(X)]/I[0 1]"), &[]);
    assert_eq!(bars(&pdf("forms-flatten", json!({}), &auto)), 2);
    let second = fill(json!(["Second"]), false, &file);
    assert_eq!(chosen(&second), ["Second"]);
    assert_eq!(
        chosen(&fill(json!(["Second", "First", "Second"]), false, &file)),
        ["First", "Second"]
    );

    // The value counts, and other readers get to see the same.
    let file = form("", "/FT/Ch/Ff 131072/Opt[(Allow)(Deny)]/V(Deny)/I[0]", &[]);
    let result = fill(json!("Deny"), false, &file);
    let doc = load(&result);
    let widget = doc.get_page_annotations(pages(&doc)[0]).unwrap()[0];
    assert!(!widget.has(b"I") || common::numbers(&doc, widget.get(b"I").unwrap()) == [1.0]);
    let result = pdf("forms-flatten", json!({}), &file);
    assert!(holds(&result, &hex("Deny")) && !holds(&result, &hex("Allow")));

    // Nine points high in a box of twenty: only one line shows, and it has to be the chosen one.
    let list = "/FT/Ch/Opt[(One)(Two)(Three)(Four)]";
    for (more, line) in [
        ("/V(Three)", "Three"),
        ("/V(One)/TI 2", "One"),
        ("/TI 1", "Two"),
    ] {
        let result = pdf(
            "forms-flatten",
            json!({}),
            &form("", &format!("{list}{more}"), &[]),
        );
        let part = common::contents(&result)
            .into_iter()
            .find(|part| part.starts_with(b"1 0 0 1 0 0 cm") && holds(part, &hex(line)))
            .unwrap();
        let text = String::from_utf8(part).unwrap();
        // The lines before the text: where it starts, and the bar behind it.
        let lines: Vec<&str> = text.lines().collect();
        let at = lines.iter().position(|row| *row == hex(line)).unwrap();
        let y: f64 = lines[at - 1].split(' ').nth(5).unwrap().parse().unwrap();
        assert!((0.0..14.0).contains(&y), "{line} is at {y}: {text}");
        assert_eq!(text.matches(bar).count(), usize::from(more.contains("/V")));
    }
    // More is chosen than can ever show.
    let long: Vec<String> = (0..90).map(|index| format!("({index})")).collect();
    let long = long.concat();
    let file = form(
        "",
        &format!("/FT/Ch/Ff 2097152/Opt[{long}]/V[(0)(89)]"),
        &[],
    );
    assert_refused("forms-flatten", json!({}), &file);
}

/// Review 10: values that something else in the file still leads to.
#[test]
fn old_values_that_are_still_in_use() {
    let secret = "SECRET";
    // The default, which a reset would bring back.
    let file = form("", "/FT/Tx/V(SECRET)/DV(SECRET)", &[]);
    assert!(!holds(&fill(json!("new"), false, &file), secret));
    let file = form("", "/FT/Tx/V(SECRET)/DV<534543524554>", &[]);
    assert!(!holds(&fill(json!("new"), false, &file), secret));
    let file = form("", "/FT/Tx/V(SECRET)/DV(usual)", &[]);
    assert!(holds(&fill(json!("new"), false, &file), "usual"));

    // A value that stands on the group. The other field in it keeps the value.
    let group = |second: &str| {
        build(&[
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R]>>>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]/MediaBox[0 0 90 90]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/Annots[5 0 R 6 0 R]>>".to_owned(),
            "<</FT/Tx/T(g)/Kids[5 0 R 6 0 R]/V(SECRET)/DV(SECRET)>>".to_owned(),
            "<</Type/Annot/Subtype/Widget/Parent 4 0 R/T(a)/Rect[0 0 90 20]>>".to_owned(),
            format!("<</Type/Annot/Subtype/Widget/Parent 4 0 R/T(b){second}/Rect[0 30 90 50]>>"),
        ])
    };
    let both = json!({ "fields": { "g.a": "new", "g.b": "other" } });
    assert!(!holds(&pdf("forms-fill", both, &group("")), secret));
    for file in [group(""), group("/V(old)")] {
        let result = pdf("forms-fill", json!({ "fields": { "g.a": "new" } }), &file);
        let values: Vec<_> = fields(&result)
            .into_iter()
            .map(|field| field.value)
            .collect();
        let other = if holds(&file, "(old)") { "old" } else { secret };
        assert_eq!(
            values,
            [
                FieldValue::Text("new".to_owned()),
                FieldValue::Text(other.to_owned())
            ]
        );
    }

    // A password, in every form.
    let file = form("", "/FT/Tx/Ff 8192/V(SECRET)/RV(<p>SECRET</p>)", &[]);
    assert_eq!(fields(&file)[0].value, FieldValue::None);
    assert!(!holds(
        &pdf("forms-fill", json!({ "fields": {} }), &file),
        secret
    ));
    let hidden = "/FT/Tx/F 2/Ff 8192/V(SECRET)/AP<</N 7 0 R>>";
    let file = form("", hidden, &[look(secret)]);
    assert!(!holds(
        &pdf("forms-fill", json!({ "fields": {} }), &file),
        secret
    ));

    // A look that is in the list of the page, and one that an entry of the trailer leads to.
    let listed = |content: &str, trailer: &str| {
        common::with_trailer(
            &[
                "<</Type/Catalog/Pages 2 0 R/AcroForm 4 0 R>>".to_owned(),
                "<</Type/Pages/Count 1/Kids[3 0 R]/MediaBox[0 0 300 300]/Resources<</XObject<</Old 7 0 R>>>>>>".to_owned(),
                "<</Type/Page/Parent 2 0 R/Annots[6 0 R]/Contents 8 0 R>>".to_owned(),
                "<</Fields[6 0 R]/DR<</Font<</Helv 5 0 R>>/XObject<</Old 7 0 R>>>>/DA(/Helv 9 Tf 0 g)>>".to_owned(),
                FONT.to_owned(),
                "<</Type/Annot/Subtype/Widget/Rect[10 10 100 30]/F 2/P 3 0 R/T(f)/FT/Tx/V(SECRET)/AP<</N 7 0 R>>>>".to_owned(),
                look(secret),
                stream("", content),
            ],
            trailer,
        )
    };
    for file in [
        listed("(x) Tj", ""),
        listed("(x) Tj", "/Private<</Old 7 0 R>>"),
    ] {
        assert!(!holds(&pdf("forms-flatten", json!({}), &file), secret));
        assert!(!holds(&fill(json!("new"), false, &file), secret));
    }
    // The page itself draws it, so it is a part of what people see.
    let file = listed("/Old Do", "");
    assert!(holds(&pdf("forms-flatten", json!({}), &file), secret));
}

/// Review 23: characters without a font, and names without an end.
#[test]
fn errors_name_only_the_field() {
    let list = form(
        "",
        "/FT/Ch/Ff 131072/Opt[(Private)<FEFFD83DDE80>]/V<FEFFD83DDE80>",
        &[],
    );
    let text = form("", "/FT/Tx/V<FEFFD83DDE80>", &[]);
    let name = "N".repeat(5000);
    for (operation, options, file) in [
        (
            "forms-fill",
            json!({ "fields": { "f": "My answer 🚀" } }),
            &text,
        ),
        ("forms-flatten", json!({}), &text),
        ("forms-flatten", json!({}), &list),
        ("forms-fill", json!({ "fields": { name: 5 } }), &text),
    ] {
        let error = call(operation, options, &[file]).unwrap_err();
        assert!([400, 422].contains(&error.status()));
        let message = error.to_string();
        for word in ["My answer", "🚀", "1F680", "Private"] {
            assert!(!message.contains(word), "{message}");
        }
        assert!(message.len() < 300, "{message}");
    }
}

/// A long text is read once, not again for each of its lines.
#[test]
fn a_long_text_in_many_lines() {
    let file = form("", "/FT/Tx/Ff 4096", &[]);
    let file = String::from_utf8(file).unwrap();
    // Large enough for all of it, in more than a thousand lines.
    let file = file.replace("[10 10 100 30]", "[0 0 300 60000]");
    let text = "word ".repeat(200_000);
    let began = Instant::now();
    let result = fill(json!(text), true, file.as_bytes());
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(fields(&result), [] as [FieldInfo; 0]);
}

/// A value that is cut off reads like another one.
#[test]
fn values_and_choices_fit_their_place() {
    let small = |field: &str, place: &str| {
        let file = String::from_utf8(form("", field, &[])).unwrap();
        file.replace("[10 10 100 30]", place).into_bytes()
    };
    // The width of each text in Helvetica, by the size it is drawn in.
    let fits = |file: &[u8], text: &str, units: f64, room: f64| {
        let part = common::contents(file)
            .into_iter()
            .find(|part| holds(part, &hex(text)) && part.starts_with(b"1 0 0 1 0 0 cm"))
            .unwrap();
        let part = String::from_utf8(part).unwrap();
        let size = part.lines().find_map(|line| {
            line.strip_suffix(" Tf")?
                .rsplit(' ')
                .next()?
                .parse::<f64>()
                .ok()
        });
        let width = size.unwrap() * units;
        assert!(
            width <= room + 0.02 && size.unwrap() >= 4.0,
            "{text}: {width} in {room}"
        );
        size.unwrap()
    };
    let list = small(
        "/FT/Ch/Opt[(100)(1000)(10000)]/V(10000)/DA(/Helv 18 Tf 0 g)",
        "[10 10 042 36]",
    );
    fits(
        &pdf("forms-flatten", json!({}), &list),
        "10000",
        0.556 * 5.0,
        30.0,
    );
    let text = |more: &str| {
        small(
            &format!("/FT/Tx/DA(/Helv 18 Tf 0 g){more}"),
            "[10 10 042 36]",
        )
    };
    for more in ["", "/Ff 4096", "/Q 2"] {
        fits(
            &fill(json!("10000"), true, &text(more)),
            "10000",
            0.556 * 5.0,
            30.0,
        );
        // A short one keeps its size.
        let size = fits(&fill(json!("1"), true, &text(more)), "1", 0.556, 30.0);
        assert_eq!(size, 18.0);
    }
    let dropdown = small(
        "/FT/Ch/Ff 131072/Opt[(10000)]/DA(/Helv 18 Tf 0 g)",
        "[10 10 042 36]",
    );
    fits(
        &fill(json!("10000"), true, &dropdown),
        "10000",
        0.556 * 5.0,
        30.0,
    );
    let long = "1".repeat(40);
    for more in ["", "/Ff 4096"] {
        let error = call(
            "forms-fill",
            json!({ "fields": { "f": long } }),
            &[&text(more)],
        );
        assert_eq!(error.unwrap_err().status(), 400);
        let held = text(&format!("{more}/V({long})"));
        assert_refused("forms-flatten", json!({}), &held);
    }
}

/// Text cannot be checked with a font whose list of letters unpacks to more than any font has.
#[test]
fn a_font_that_unpacks_to_a_great_deal() {
    let file = |padding: usize| {
        let map = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap 1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfrange <41> <5A> <0041> endbfrange endcmap end end".to_owned()
            + &" ".repeat(padding);
        let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
        std::io::Write::write_all(&mut packer, map.as_bytes()).unwrap();
        let packed: Vec<String> = packer
            .finish()
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let map = stream(
            "/Filter[/ASCIIHexDecode/FlateDecode]",
            &format!("{}>", packed.concat()),
        );
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 9 0 R>>".to_owned();
        let look = stream(
            "/Type/XObject/Subtype/Form/BBox[0 0 90 20]/Resources<</Font<</Own 8 0 R>>>>",
            "BT /Own 9 Tf 2 5 Td (SAME) Tj ET",
        );
        form("", "/FT/Tx/V(SAME)/AP<</N 7 0 R>>", &[look, font, map])
    };
    for (padding, stays) in [(10, true), (100 << 20, false)] {
        let result = pdf("forms-flatten", json!({}), &file(padding));
        assert_eq!(holds(&result, "(SAME) Tj"), stays, "{padding}");
        assert_eq!(holds(&result, &hex("SAME")), !stays, "{padding}");
    }
}
