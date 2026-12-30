//! Folders of documents instead of requests, for `fidelity/accept.py`, which decides what is verified,
//! and `fidelity/prove.py`, which proves templates.

use std::io::Error;
use std::path::Path;
use std::time::Duration;

use pdf_maker::render::survey::Survey;
use pdf_maker::render::template::engine;
use pdf_maker::render::{Failure, RenderLimits, Renderer};
use pdf_maker::{options, worker};

/// Renders every document of a folder, and writes what each is made of or why it is refused to
/// `keys.json`. `try` does not ask what is verified, `prove` tells how each is built, and `check` does
/// as the service does.
pub fn render(fonts: &Path, designs: &Path, out: &Path, how: &str) -> std::io::Result<()> {
    let limits = RenderLimits {
        max_pages: 1000,
        max_output_bytes: 100 << 20,
        time: Duration::from_secs(60),
        memory: 1 << 30,
    };
    let new = || Renderer::new(fonts, Some(0));
    let mut renderer = match how {
        "prove" => new()?.proving(),
        "check" => worker::renderer(fonts)?,
        _ => new()?.trying(),
    };
    let trying = how == "try";
    let mut all = serde_json::Map::new();
    let mut files: Vec<_> = std::fs::read_dir(designs)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    files.sort();
    for file in files {
        let extension = file.extension().and_then(|end| end.to_str());
        let markdown = extension == Some("md");
        if !markdown && extension != Some("html") {
            continue;
        }
        let name = file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let source = std::fs::read_to_string(&file)?;
        let given = file.with_extension("json");
        let given: Option<serde_json::Value> = if given.exists() {
            Some(serde_json::from_slice(&std::fs::read(given)?)?)
        } else {
            None
        };
        let (html, page) = if markdown {
            let options = options::parse_markdown(given.as_ref()).map_err(Error::other)?;
            let html =
                pdf_maker::markdown::page(&source, options.template, options.title.as_deref())
                    .map_err(Error::other)?;
            (html, options.page)
        } else {
            (
                source,
                options::parse_html(given.as_ref()).map_err(Error::other)?,
            )
        };
        let (survey, _) = Survey::of(&html, &page);
        let mut one = serde_json::json!({ "keys": survey.keys, "failure": "" });
        match renderer.render(&html, &page, limits) {
            Ok(rendered) => {
                std::fs::write(out.join(format!("{name}.pdf")), rendered.pdf)?;
                if how == "prove" {
                    one["shape"] = serde_json::to_value(rendered.shape)?;
                }
            }
            Err(Failure::NeedsBrowser(reasons)) if !trying => {
                one["failure"] = serde_json::to_value(reasons)?;
            }
            Err(failure) => one["failure"] = format!("{failure:?}").into(),
        }
        all.insert(name, one);
    }
    if !trying {
        std::fs::write(out.join("engine"), engine())?;
    }
    std::fs::write(out.join("keys.json"), serde_json::to_vec(&all)?)
}
