//! The body of a request to the public API: files and fields of a form, or JSON.

use std::io::Read;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use flate2::read::{MultiGzDecoder, ZlibDecoder};
use futures_util::StreamExt;
use isolation::data::Data;
use serde_json::{Map, Value};

use super::problem::Problem;
use crate::app::App;
use crate::json;
use crate::web::{self, Unread};

const MOST_FILES: usize = 100;
const MOST_FIELDS: usize = 200;
/// The fields of a form are few and small, but for a document to render: 5 million characters.
const MOST_IN_FIELDS: u64 = 32 << 20;
/// Beside files they are options.
const MOST_BESIDE_FILES: u64 = 1 << 20;

/// All fields that a JSON request can have. `fileIds` and `options` are for all routes; the others
/// are what the render routes also take without `options`.
const FIELDS: [&str; 10] = [
    "fileIds",
    "options",
    "html",
    "markdown",
    "format",
    "printBackground",
    "margin",
    "navigationTimeoutMs",
    "template",
    "title",
];

/// A file of a form.
pub struct Upload {
    pub name: String,
    pub mime: String,
    pub data: Data,
}

/// What a request brought.
#[derive(Default)]
pub struct Input {
    pub files: Vec<Upload>,
    /// `None` when there was no body, or one of a type that nobody reads.
    pub body: Option<Value>,
}

/// The one field in which a route takes files.
#[derive(Clone, Copy)]
pub struct FileField {
    pub name: &'static str,
    pub most: usize,
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> &str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

/// Reads the body, for a route that takes files in `field` or none at all.
pub async fn read(
    app: &App,
    headers: &HeaderMap,
    body: Body,
    field: Option<FileField>,
) -> Result<Input, Problem> {
    let content_type = header_text(headers, header::CONTENT_TYPE);
    let kind = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match kind.as_str() {
        "multipart/form-data" => multipart(app, headers, body, field).await,
        "application/json" => Ok(Input {
            body: text(app, headers, body, parse_json).await?,
            ..Input::default()
        }),
        "application/x-www-form-urlencoded" => Ok(Input {
            body: text(app, headers, body, |text| Ok(parse_query(text))).await?,
            ..Input::default()
        }),
        _ => {
            web::discard(body);
            Ok(Input::default())
        }
    }
}

/// Reads a small body of text, on a thread that may take its time.
async fn text(
    app: &App,
    headers: &HeaderMap,
    body: Body,
    parse: fn(&str) -> Result<Value, Problem>,
) -> Result<Option<Value>, Problem> {
    if !headers.contains_key(header::CONTENT_LENGTH)
        && !headers.contains_key(header::TRANSFER_ENCODING)
    {
        return Ok(None);
    }
    let unsupported = |what: String| {
        Err(Problem::http(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("unsupported {what}"),
        ))
    };
    let charset = header_text(headers, header::CONTENT_TYPE)
        .split(';')
        .skip(1)
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, charset)| charset.trim().trim_matches('"').to_ascii_uppercase());
    if let Some(charset) = charset
        && !["UTF-8", "UTF8", "US-ASCII"].contains(&charset.as_str())
    {
        web::discard(body);
        return unsupported(format!("charset \"{charset}\""));
    }
    let encoding = header_text(headers, header::CONTENT_ENCODING).to_ascii_lowercase();
    let unpack: fn(Data) -> Box<dyn Read> = match encoding.as_str() {
        "" | "identity" => |data| Box::new(data.reader()),
        "gzip" => |data| Box::new(MultiGzDecoder::new(data.reader())),
        "deflate" => |data| Box::new(ZlibDecoder::new(data.reader())),
        _ => {
            web::discard(body);
            return unsupported(format!("content encoding \"{encoding}\""));
        }
    };
    let largest = app.config.api.max_json_bytes;
    let data = web::read(body, largest, &app.spool).await?;
    let read = app
        .think(move || {
            let mut all = Vec::new();
            let parsed = match unpack(data).take(largest + 1).read_to_end(&mut all) {
                Err(error) => Err(Problem::bad(error.to_string())),
                Ok(_) if all.len() as u64 > largest => Err(Unread::TooLarge.into()),
                Ok(_) => parse(&String::from_utf8_lossy(&all)),
            };
            Ok(parsed)
        })
        .await??;
    Ok(Some(read))
}

fn parse_json(text: &str) -> Result<Value, Problem> {
    if text.is_empty() {
        return Ok(Map::new().into());
    }
    let start = text.trim_start_matches([' ', '\t', '\n', '\r']);
    match start.chars().next() {
        Some('{' | '[') => {}
        Some(other) => {
            let at = text.len() - start.len();
            return Err(Problem::bad(json::unexpected(text, at, other)));
        }
        None => return Err(Problem::bad("Unexpected end of JSON input")),
    }
    json::parse_request(text, &FIELDS).map_err(|error| Problem::bad(json::complaint(text, &error)))
}

fn decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        let code = (*byte == b'%')
            .then(|| after.get(..2))
            .flatten()
            .filter(|code| code.iter().all(u8::is_ascii_hexdigit))
            .and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok());
        rest = after;
        match code {
            Some(code) => {
                out.push(code);
                rest = &after[2..];
            }
            None => out.push(if *byte == b'+' { b' ' } else { *byte }),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(text: &str) -> Value {
    let mut fields = Map::new();
    for pair in text.split('&').filter(|pair| !pair.is_empty()).take(1000) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        append(&mut fields, &decode(name), decode(value));
    }
    fields.into()
}

/// Adds a field whose name may have steps: `a[]` is a list, `a[b]` an object. A name that comes
/// again makes a list as well.
fn append(fields: &mut Map<String, Value>, name: &str, value: String) {
    let (first, rest) = name
        .find('[')
        .filter(|at| *at > 0 && name.ends_with(']'))
        .map_or((name, ""), |at| name.split_at(at));
    let steps: Vec<&str> = if rest.is_empty() {
        Vec::new()
    } else {
        rest[1..rest.len() - 1].split("][").take(32).collect()
    };
    let slot = fields.entry(first).or_insert(Value::Null);
    set(slot, &steps, value);
}

fn set(slot: &mut Value, steps: &[&str], value: String) {
    let Some((step, rest)) = steps.split_first() else {
        match slot {
            Value::Null => *slot = value.into(),
            Value::Array(list) => list.push(value.into()),
            Value::Object(object) => {
                object.insert(String::new(), value.into());
            }
            other => *other = vec![other.take(), value.into()].into(),
        }
        return;
    };
    let in_list = step.is_empty() || step.bytes().all(|byte| byte.is_ascii_digit());
    if slot.is_null() {
        *slot = if in_list {
            Value::Array(Vec::new())
        } else {
            Value::Object(Map::new())
        };
    }
    match slot {
        Value::Array(list) => {
            let mut item = Value::Null;
            set(&mut item, rest, value);
            list.push(item);
        }
        Value::Object(object) => {
            let slot = object.entry(*step).or_insert(Value::Null);
            set(slot, rest, value);
        }
        other => {
            let mut item = Value::Null;
            set(&mut item, rest, value);
            *other = vec![other.take(), item].into();
        }
    }
}

/// The name in `filename*=UTF-8''r%C3%A9sum%C3%A9.pdf`, which counts more than a plain one.
fn encoded_name(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::CONTENT_DISPOSITION)?.to_str().ok()?;
    let name = value
        .split(';')
        .find_map(|part| part.trim().strip_prefix("filename*="))?;
    let (charset, rest) = name.trim_matches('"').split_once('\'')?;
    let (_, name) = rest.split_once('\'')?;
    // A plus sign stands for itself here.
    charset
        .eq_ignore_ascii_case("utf-8")
        .then(|| decode(&name.replace('+', "%2B")))
}

/// The last part of a path, of either system.
fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

async fn multipart(
    app: &App,
    headers: &HeaderMap,
    body: Body,
    field: Option<FileField>,
) -> Result<Input, Problem> {
    let Some(size) = web::declared(headers) else {
        web::discard(body);
        return Err(Problem::http(
            StatusCode::LENGTH_REQUIRED,
            "Multipart uploads must declare their Content-Length.",
        ));
    };
    let largest = app.config.api.max_upload_bytes();
    if size > largest {
        web::discard(body);
        return Err(Problem::too_large(format!(
            "Uploads are limited to {} MB.",
            app.config.api.max_upload_mb
        )));
    }
    let Ok(boundary) = multer::parse_boundary(header_text(headers, header::CONTENT_TYPE)) else {
        web::discard(body);
        return Err(Problem::bad("Multipart: Boundary not found"));
    };
    if size == 0 {
        return Err(Problem::bad("Multipart: Unexpected end of form"));
    }
    // What is left after an error is read and dropped, so that the client gets to the answer.
    let mut stream = body.into_data_stream();
    let read = {
        let parts = multer::Multipart::new(stream.by_ref(), boundary);
        tokio::time::timeout(web::UPLOAD_TIME, read_parts(app, parts, field)).await
    };
    let read = read.unwrap_or_else(|_| Err(Unread::Late.into()));
    if read.is_err() {
        web::discard(Body::from_stream(stream));
    }
    read
}

fn broken(error: multer::Error) -> Problem {
    match error {
        multer::Error::StreamReadFailed(_) => Unread::Broken.into(),
        multer::Error::IncompleteStream
        | multer::Error::IncompleteFieldData { .. }
        | multer::Error::IncompleteHeaders => Problem::bad("Multipart: Unexpected end of form"),
        _ => Problem::bad("Multipart: Malformed part header"),
    }
}

async fn read_parts(
    app: &App,
    mut parts: multer::Multipart<'_>,
    field: Option<FileField>,
) -> Result<Input, Problem> {
    let mut files: Vec<Upload> = Vec::new();
    let mut texts: Vec<(String, Data)> = Vec::new();
    let mut in_fields = 0;
    let most_in_fields = if field.is_some() {
        MOST_BESIDE_FILES
    } else {
        MOST_IN_FIELDS
    };
    while let Some(mut part) = parts.next_field().await.map_err(broken)? {
        let Some(name) = part.name().map(str::to_owned) else {
            if part.headers().contains_key(header::CONTENT_DISPOSITION) {
                return Err(Problem::bad("Field name missing"));
            }
            continue;
        };
        let mime = part.content_type().map_or_else(
            || "text/plain".to_owned(),
            |mime| mime.essence_str().to_owned(),
        );
        let file = match encoded_name(part.headers()).or(part.file_name().map(str::to_owned)) {
            Some(file) => Some(base_name(&file).to_owned()),
            None => (mime == "application/octet-stream").then(String::new),
        };
        let mut writer = app.spool.writer();
        if let Some(file) = &file {
            // A form sends one without a name when nobody chose a file.
            if file.is_empty() {
                continue;
            }
            let taken = files.len();
            if taken == MOST_FILES {
                return Err(Problem::bad("Too many files"));
            }
            if field.is_none_or(|field| field.name != name || field.most == taken) {
                return Err(Problem::bad(format!("Unexpected file field - {name}")));
            }
        } else if texts.len() == MOST_FIELDS {
            return Err(Problem::bad("Too many fields"));
        }
        while let Some(data) = part.chunk().await.map_err(broken)? {
            if file.is_none() {
                in_fields += data.len() as u64;
                if in_fields > most_in_fields {
                    return Err(Problem::too_large("Field value too long"));
                }
            }
            writer.push(&data).await?;
        }
        let data = writer.finish().await?;
        match file {
            Some(file) => files.push(Upload {
                name: file,
                mime,
                data,
            }),
            None => texts.push((name, data)),
        }
    }
    let body = app
        .think(move || {
            let mut fields = Map::new();
            for (name, data) in texts {
                let text = data.read().map_err(|error| web::storage_failed(&error))?;
                append(
                    &mut fields,
                    &name,
                    String::from_utf8_lossy(&text).into_owned(),
                );
            }
            Ok(Value::from(fields))
        })
        .await?;
    Ok(Input {
        files,
        body: Some(body),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_names_with_steps() {
        let query = "a=1&b=1&b=2&c[]=x&d[e]=y&d[f][]=z&g[0]=p&g[1]=q&h=%7B%22i%22%3A+1%7D&%E0%A4%A";
        assert_eq!(
            parse_query(query),
            json!({
                "a": "1", "b": ["1", "2"], "c": ["x"], "d": { "e": "y", "f": ["z"] },
                "g": ["p", "q"], "h": "{\"i\": 1}", "\u{FFFD}%A": "",
            })
        );
    }
}
