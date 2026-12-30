//! The OpenAPI document and the page that shows it, which is Swagger UI.

use std::collections::HashMap;
use std::path::Path;

use isolation::data::Data;
use serde_json::{Value, json};

const JSON: &str = include_str!("openapi.json");
const YAML: &str = include_str!("openapi.yaml");
const PAGE: &str = include_str!("docs.html");
const START: &str = include_str!("docs.js");

/// The files of Swagger UI, which is not part of the program.
const FILES: [(&str, &str); 5] = [
    ("swagger-ui.css", "text/css; charset=utf-8"),
    ("swagger-ui-bundle.js", "text/javascript; charset=utf-8"),
    (
        "swagger-ui-standalone-preset.js",
        "text/javascript; charset=utf-8",
    ),
    ("favicon-32x32.png", "image/png"),
    ("favicon-16x16.png", "image/png"),
];

/// All pages by their path below `/api`.
#[derive(Default)]
pub struct Docs(HashMap<String, (&'static str, Data)>);

impl Docs {
    /// `directory` holds the files of Swagger UI. Without them only the document is there.
    pub fn open(directory: &Path) -> Self {
        let document: Value = serde_json::from_str(JSON).unwrap_or_default();
        let options = json!({ "swaggerDoc": document, "customOptions": {} });
        let options = serde_json::to_string_pretty(&options).unwrap_or_default();
        let page = |base: &str| PAGE.replace("{base}", base);
        let html = "text/html; charset=utf-8";
        let mut all: HashMap<String, (&'static str, Data)> = HashMap::from([
            (
                "/docs-json".to_owned(),
                (
                    "application/json; charset=utf-8",
                    document.to_string().into(),
                ),
            ),
            (
                "/docs-yaml".to_owned(),
                ("text/yaml; charset=utf-8", YAML.into()),
            ),
            ("/docs".to_owned(), (html, page("./docs/").into())),
            ("/docs/".to_owned(), (html, page("./").into())),
            ("/docs/index.html".to_owned(), (html, page("./").into())),
            (
                "/docs/swagger-ui-init.js".to_owned(),
                (
                    "application/javascript; charset=utf-8",
                    START.replace("{options}", &options).into(),
                ),
            ),
        ]);
        for (name, kind) in FILES {
            match std::fs::read(directory.join(name)) {
                Ok(file) => {
                    all.insert(format!("/docs/{name}"), (kind, file.into()));
                }
                Err(error) => eprintln!(
                    "pdf-everything: the docs page lacks {}: {error}",
                    directory.join(name).display()
                ),
            }
        }
        Self(all)
    }

    pub fn get(&self, path: &str) -> Option<(&'static str, Data)> {
        self.0.get(path).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_the_routes_that_there_are() {
        let document: Value = serde_json::from_str(JSON).unwrap();
        let paths: Vec<&String> = document["paths"].as_object().unwrap().keys().collect();
        for operation in &super::super::operations::OPERATIONS {
            let path = format!("/api{}", operation.path);
            assert!(paths.contains(&&path), "{path}");
        }
        // Health, and three for stored files.
        assert_eq!(paths.len(), super::super::operations::OPERATIONS.len() + 4);
        for path in paths {
            assert!(YAML.contains(&format!("\n  {path}:\n")), "{path}");
        }
    }
}
