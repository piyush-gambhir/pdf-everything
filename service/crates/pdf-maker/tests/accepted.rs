//! `src/render/accepted.txt` holds what the designs of `fidelity/` hold, and nothing more. There
//! each of them is compared with Chromium, so no key is accepted without that proof.

use std::collections::BTreeSet;
use std::path::Path;

use pdf_maker::render::survey::Survey;
use pdf_maker::{markdown, options};
use serde_json::Value;

#[test]
fn every_accepted_key_stands_in_a_design() {
    let designs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fidelity/designs");
    let json = |path: &Path| -> Option<Value> {
        let text = std::fs::read_to_string(path).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    };
    let expected = json(&designs.join("expected.json")).unwrap();
    let mut proven = BTreeSet::new();
    for entry in std::fs::read_dir(&designs).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap();
        let end = path.extension().unwrap();
        if end == "json" || expected[name].get("refused").is_some() {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let given = json(&path.with_extension("json"));
        let (html, page) = if end == "md" {
            let options = options::parse_markdown(given.as_ref()).unwrap();
            let html = markdown::page(&source, options.template, options.title.as_deref());
            (html.unwrap(), options.page)
        } else {
            (source, options::parse_html(given.as_ref()).unwrap())
        };
        proven.extend(Survey::of(&html, &page).0.keys);
    }
    let accepted: BTreeSet<String> = include_str!("../src/render/accepted.txt")
        .lines()
        .map(str::to_owned)
        .collect();
    let unproven: Vec<_> = accepted.difference(&proven).collect();
    let forgotten: Vec<_> = proven.difference(&accepted).collect();
    assert!(unproven.is_empty(), "no design holds {unproven:?}");
    assert!(
        forgotten.is_empty(),
        "run fidelity/accept.py for {forgotten:?}"
    );
}
