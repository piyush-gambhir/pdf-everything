//! The words that a reason may hold. Everything else in a key comes from the document, where it may
//! be private: a reason reaches the caller and the logs.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;

/// Whether a word is a name of CSS, HTML or SVG.
pub fn known(word: &str) -> bool {
    static NAMES: OnceLock<HashSet<&'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| include_str!("names.txt").lines().collect())
        .contains(word)
}

/// A name, or in its place that it is none.
pub fn name<'a>(word: &'a str, or: &'static str) -> Cow<'a, str> {
    if known(word) { word.into() } else { or.into() }
}

/// The same for the words of an attribute.
pub fn all<'a>(words: &'a str, or: &'static str) -> Cow<'a, str> {
    if words.len() < 60
        && words
            .split([' ', ','])
            .all(|word| word.is_empty() || known(word))
    {
        words.into()
    } else {
        or.into()
    }
}

/// The selector of a page rule: the pages have few names of their own.
pub fn page(selector: &str) -> &str {
    if [":first", ":left", ":right", ":blank"].contains(&selector) {
        selector
    } else {
        "unknown"
    }
}
