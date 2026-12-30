//! Images that are not what they say.

mod common;

use std::io::Write;
use std::time::{Duration, Instant};

use base64_simd::STANDARD;
use common::call;
use pdf_tools::error::Error;
use serde_json::json;

fn refused(file: &[u8]) {
    match call("images-to-pdf", json!({}), &[file]) {
        Err(Error::BadRequest(_)) => {}
        other => panic!("{:?}", other.map(|_| "a PDF")),
    }
}

fn packed(text: &str) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder.write_all(text.as_bytes()).unwrap();
    encoder.finish().unwrap()
}

fn svg(inside: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' width='9' height='9'>{inside}</svg>"
    )
}

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut file = Vec::new();
    jpeg_encoder::Encoder::new(&mut file, 80)
        .encode(
            &vec![90; usize::from(width) * usize::from(height)],
            width,
            height,
            jpeg_encoder::ColorType::Luma,
        )
        .unwrap();
    file
}

#[test]
fn jpegs_without_a_picture_or_with_too_much_of_one() {
    refused(&[0xFF, 0xD8, 0xFF, 0xC0, 0, 0x11, 8, 0, 1, 0, 1, 3]);
    let good = jpeg(64, 48);
    assert!(call("images-to-pdf", json!({}), &[&good]).is_ok());
    let scan = good
        .windows(2)
        .position(|marker| marker == [0xFF, 0xDA])
        .unwrap();
    refused(&good[..scan]);
    refused(&good[..scan + 6]);
    // Cut off in the picture, with and without an end mark behind it.
    let data = scan + 2 + usize::from(good[scan + 2]) * 256 + usize::from(good[scan + 3]);
    for end in [data + 1, data + 3, good.len() - 2] {
        refused(&good[..end]);
    }
    refused(&[&good[..=data], &[0xFF, 0xD9]].concat());
    // The same picture, which says that it is 65500 pixels wide and high.
    let mut large = good.clone();
    let frame = large
        .windows(2)
        .position(|marker| marker == [0xFF, 0xC0])
        .unwrap();
    large[frame + 5..frame + 9].copy_from_slice(&[0xFF, 0xDC, 0xFF, 0xDC]);
    refused(&large);
}

#[test]
fn small_svgs_that_unpack_to_a_great_deal() {
    let began = Instant::now();
    let spaces = " ".repeat(400 << 20);
    refused(&packed(&svg(&spaces)));
    // Packed twice, each time by less than a limit would notice.
    let twice = |file: Vec<u8>| {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
        encoder.write_all(&file).unwrap();
        encoder.finish().unwrap()
    };
    refused(&twice(packed(&svg(&spaces[..33 << 20]))));
    drop(spaces);
    assert!(
        call(
            "images-to-pdf",
            json!({}),
            &[&packed(&svg("<rect width='9' height='9'/>"))]
        )
        .is_ok()
    );
    // One inside another, forty deep.
    let mut nested = svg("<rect width='9' height='9'/>");
    for _ in 0..12 {
        let data = STANDARD.encode_to_string(&nested);
        nested = svg(&format!(
            "<image width='9' height='9' href='data:image/svg+xml;base64,{data}'/>"
        ));
    }
    refused(nested.as_bytes());
    let inner = STANDARD.encode_to_string(packed(&svg(&" ".repeat(100 << 20))));
    refused(
        svg(&format!(
            "<image width='9' height='9' href='data:image/svg+xml;base64,{inner}'/>"
        ))
        .as_bytes(),
    );
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn an_svg_cannot_show_a_file_of_the_server() {
    // A picture that is there and that anyone here can read.
    let path = std::env::temp_dir().join("pdf-tools-outside.png");
    let mut pixels = image::RgbImage::new(9, 9);
    pixels
        .pixels_mut()
        .for_each(|pixel| *pixel = image::Rgb([200, 30, 10]));
    pixels.save(&path).unwrap();
    let plain = |href: &str| {
        let file = svg(&format!("<image width='9' height='9' href='{href}'/>"));
        match call(
            "images-to-pdf",
            json!({ "pageSize": "auto" }),
            &[file.as_bytes()],
        )
        .unwrap()
        {
            pdf_tools::operations::Output::Pdf(pdf) => common::contents(&pdf).remove(0),
            other => panic!("{other:?}"),
        }
    };
    let picture = |pdf: &[u8]| {
        let doc = lopdf::Document::load_mem(pdf).unwrap();
        doc.objects
            .values()
            .find_map(|object| {
                object
                    .as_stream()
                    .ok()
                    .filter(|stream| stream.dict.has(b"ColorSpace"))
            })
            .unwrap()
            .content
            .clone()
    };
    let nothing = picture(&plain(""));
    assert_eq!(picture(&plain(path.to_str().unwrap())), nothing);
    assert_eq!(
        picture(&plain(&format!("file://{}", path.display()))),
        nothing
    );
    // The same picture inside the SVG does show, so the comparison can tell.
    let data = STANDARD.encode_to_string(std::fs::read(&path).unwrap());
    assert_ne!(
        picture(&plain(&format!("data:image/png;base64,{data}"))),
        nothing
    );
}
