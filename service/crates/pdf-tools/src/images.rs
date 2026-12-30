//! A PDF from images, one on each page.
//!
//! A JPEG goes in as it is. A PNG keeps every pixel, with its transparency. The other formats
//! become JPEGs, on black where they are transparent.

use std::borrow::Cow;
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::error::{Error, Result};
use crate::fonts::FontFiles;
use crate::ops::Ops;
use crate::options::{Fit, Images, Orientation};
use crate::pdf::{self, numbers};

/// As many as a square of 16383 pixels has.
const MOST_PIXELS: u64 = 16383 * 16383;

const JPEG_QUALITY: u8 = 90;

/// The most text an SVG may have, also when it arrives packed.
const LARGEST_SVG: usize = 32 << 20;

struct Picture {
    width: u32,
    height: u32,
    object: ObjectId,
}

pub fn to_pdf(
    files: Vec<Vec<u8>>,
    options: &Images,
    fonts: &mut FontFiles,
    memory: u64,
) -> Result<Vec<u8>> {
    if files.is_empty() {
        return Err(Error::EmptyInput(
            "At least one image is required".to_owned(),
        ));
    }
    let mut doc = pdf::new_document();
    let root = doc.new_object_id();
    let mut pages: Vec<Object> = Vec::new();
    for (index, file) in files.into_iter().enumerate() {
        let picture = embed(&mut doc, file, fonts, memory).map_err(|error| match error {
            Error::BadRequest(message) => {
                Error::bad(format!("Image {} cannot be used: {message}", index + 1))
            }
            other => other,
        })?;
        let page = page(&mut doc, &picture, options, root);
        pages.push(page.into());
    }
    let mut tree = Dictionary::new();
    tree.set("Type", "Pages");
    tree.set("Count", pages.len() as i64);
    tree.set("Kids", pages);
    doc.objects.insert(root, tree.into());
    let mut catalog = Dictionary::new();
    catalog.set("Type", "Catalog");
    catalog.set("Pages", root);
    let catalog = doc.add_object(catalog);
    doc.trailer.set("Root", catalog);
    pdf::save(doc, u64::MAX)
}

fn page(doc: &mut Document, picture: &Picture, options: &Images, parent: ObjectId) -> ObjectId {
    let (width, height) = (f64::from(picture.width), f64::from(picture.height));
    let margin = options.margin;
    let (paper_width, paper_height) = match options.page_size {
        None => (width + margin * 2.0, height + margin * 2.0),
        Some((short, long)) => {
            let lies = options.orientation == Orientation::Landscape
                || (options.orientation == Orientation::Auto && width > height);
            if lies { (long, short) } else { (short, long) }
        }
    };
    let (room_across, room_down) = (paper_width - margin * 2.0, paper_height - margin * 2.0);
    let (across, down) = (room_across / width, room_down / height);
    let (across, down) = match options.fit {
        Fit::Stretch => (across, down),
        Fit::Contain => (across.min(down), across.min(down)),
        Fit::Cover => (across.max(down), across.max(down)),
    };
    let (drawn_width, drawn_height) = (width * across, height * down);
    let mut ops = Ops::new();
    ops.save()
        .matrix([
            drawn_width,
            0.0,
            0.0,
            drawn_height,
            margin + (room_across - drawn_width) / 2.0,
            margin + (room_down - drawn_height) / 2.0,
        ])
        .raw("/Image Do")
        .restore();
    let contents = doc.add_object(Stream::new(Dictionary::new(), ops.into_bytes()));

    let mut images = Dictionary::new();
    images.set("Image", picture.object);
    let mut resources = Dictionary::new();
    resources.set("XObject", images);
    let mut page = Dictionary::new();
    page.set("Type", "Page");
    page.set("Parent", parent);
    page.set("MediaBox", numbers([0.0, 0.0, paper_width, paper_height]));
    page.set("Resources", resources);
    page.set("Contents", contents);
    doc.add_object(page)
}

fn embed(doc: &mut Document, file: Vec<u8>, fonts: &mut FontFiles, memory: u64) -> Result<Picture> {
    if file.starts_with(&[0xFF, 0xD8]) {
        return embed_jpeg(doc, file);
    }
    if is_svg(&file) {
        let (width, height, pixels) = draw_svg(&file, fonts, memory)?;
        return embed_as_jpeg(doc, width, height, &pixels, true);
    }
    let format = image::guess_format(&file).ok();
    let is_png = format == Some(ImageFormat::Png);
    let known = matches!(
        format,
        Some(ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif | ImageFormat::Tiff)
    ) || (cfg!(feature = "avif") && format == Some(ImageFormat::Avif));
    let Some(format) = format.filter(|_| known) else {
        return Err(Error::bad(
            "it is not a JPEG, PNG, WebP, GIF, TIFF, AVIF or SVG file",
        ));
    };
    let image = decode(&file, format, memory)?;
    drop(file);
    let (width, height) = (image.width(), image.height());
    if is_png {
        return embed_pixels(doc, image);
    }
    let colored = image.color().has_color();
    if !image.color().has_alpha() {
        let pixels = if colored {
            image.into_rgb8().into_raw()
        } else {
            image.into_luma8().into_raw()
        };
        return embed_as_jpeg(doc, width, height, &pixels, colored);
    }
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in image.into_rgba8().pixels() {
        let [red, green, blue, alpha] = pixel.0.map(u16::from);
        pixels.extend([red, green, blue].map(|part| ((part * alpha + 127) / 255) as u8));
    }
    embed_as_jpeg(doc, width, height, &pixels, true)
}

fn check_size(width: u32, height: u32, memory: u64) -> Result<()> {
    let pixels = u64::from(width) * u64::from(height);
    // It is held twice while it is converted, with four bytes for a pixel.
    if pixels == 0 || pixels > MOST_PIXELS || pixels.saturating_mul(8) > memory {
        return Err(Error::bad(format!(
            "{width} x {height} pixels are too many or too few"
        )));
    }
    Ok(())
}

fn decode(file: &[u8], format: ImageFormat, memory: u64) -> Result<DynamicImage> {
    let unusable = |error: image::ImageError| Error::bad(format!("it is damaged ({error})"));
    let mut reader = ImageReader::with_format(Cursor::new(file), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(memory / 2);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unusable)?;
    let (width, height) = decoder.dimensions();
    check_size(width, height, memory)?;
    let profile = decoder.icc_profile().ok().flatten();
    let image = DynamicImage::from_decoder(decoder).map_err(unusable)?;
    Ok(match profile {
        Some(profile) => to_srgb(image, &profile),
        None => image,
    })
}

/// Colours of a file that brings its own profile, as those of a screen. One that cannot be read is
/// ignored.
fn to_srgb(image: DynamicImage, profile: &[u8]) -> DynamicImage {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
    if !image.color().has_color() {
        return image;
    }
    let Ok(from) = ColorProfile::new_from_slice(profile) else {
        return image;
    };
    if from.color_space != DataColorSpace::Rgb {
        return image;
    }
    let layout = if image.color().has_alpha() {
        Layout::Rgba
    } else {
        Layout::Rgb
    };
    let options = TransformOptions::default();
    let Ok(transform) =
        from.create_transform_8bit(layout, &ColorProfile::new_srgb(), layout, options)
    else {
        return image;
    };
    if image.color().has_alpha() {
        let mut pixels = image.into_rgba8();
        let before = pixels.as_raw().clone();
        // The lengths are the same, which is all that it can object to.
        let _ = transform.transform(&before, &mut pixels);
        pixels.into()
    } else {
        let mut pixels = image.into_rgb8();
        let before = pixels.as_raw().clone();
        let _ = transform.transform(&before, &mut pixels);
        pixels.into()
    }
}

fn image_entries(width: u32, height: u32, colors: &str) -> Dictionary {
    let mut dict = Dictionary::new();
    dict.set("Type", "XObject");
    dict.set("Subtype", "Image");
    dict.set("Width", i64::from(width));
    dict.set("Height", i64::from(height));
    dict.set("BitsPerComponent", 8);
    dict.set("ColorSpace", colors);
    dict
}

/// Every pixel, with the transparency as a mask.
fn embed_pixels(doc: &mut Document, image: DynamicImage) -> Result<Picture> {
    let (width, height) = (image.width(), image.height());
    let (colors, pixels, mask) = if image.color().has_alpha() {
        let image = image.into_rgba8();
        let mut mask = Vec::with_capacity(image.len() / 4);
        let mut pixels = Vec::with_capacity(image.len() / 4 * 3);
        for pixel in image.pixels() {
            let [red, green, blue, alpha] = pixel.0;
            pixels.extend([red, green, blue]);
            mask.push(alpha);
        }
        let see_through = mask.iter().any(|alpha| *alpha != 255);
        ("DeviceRGB", pixels, see_through.then_some(mask))
    } else if image.color().has_color() {
        ("DeviceRGB", image.into_rgb8().into_raw(), None)
    } else {
        ("DeviceGray", image.into_luma8().into_raw(), None)
    };
    let mut entries = image_entries(width, height, colors);
    if let Some(mask) = mask {
        let mask = pdf::stream(image_entries(width, height, "DeviceGray"), &mask)?;
        entries.set("SMask", doc.add_object(mask));
    }
    let object = pdf::stream(entries, &pixels)?;
    Ok(Picture {
        width,
        height,
        object: doc.add_object(object),
    })
}

fn embed_as_jpeg(
    doc: &mut Document,
    width: u32,
    height: u32,
    pixels: &[u8],
    colored: bool,
) -> Result<Picture> {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    let (Ok(across), Ok(down)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(Error::bad("it is wider or higher than 65535 pixels"));
    };
    let mut jpeg = Vec::new();
    let mut encoder = Encoder::new(&mut jpeg, JPEG_QUALITY);
    encoder.set_sampling_factor(SamplingFactor::F_2_2);
    let kind = if colored {
        ColorType::Rgb
    } else {
        ColorType::Luma
    };
    encoder
        .encode(pixels, across, down, kind)
        .map_err(|error| Error::Failed(error.to_string()))?;
    embed_jpeg(doc, jpeg)
}

fn embed_jpeg(doc: &mut Document, file: Vec<u8>) -> Result<Picture> {
    let Some((bits, width, height, channels)) = jpeg_size(&file) else {
        return Err(Error::bad("it is a damaged JPEG"));
    };
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(Error::bad(format!(
            "{width} x {height} pixels are too many"
        )));
    }
    let colors = match channels {
        1 => "DeviceGray",
        3 => "DeviceRGB",
        4 => "DeviceCMYK",
        _ => return Err(Error::bad("it is a JPEG with an unknown kind of colours")),
    };
    let mut entries = image_entries(width, height, colors);
    entries.set("BitsPerComponent", i64::from(bits));
    entries.set("Filter", "DCTDecode");
    if channels == 4 {
        // The programs that write such files store the colours the other way round.
        entries.set("Decode", numbers([1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0]));
    }
    let object = doc.add_object(Stream::new(entries, file).with_compression(false));
    Ok(Picture {
        width,
        height,
        object,
    })
}

/// Bits, width, height and channels, of a JPEG that goes on to its end mark and has enough data
/// for its size.
fn jpeg_size(file: &[u8]) -> Option<(u8, u32, u32, u8)> {
    let mut at = 2;
    let mut size = None;
    let mut least = 0;
    let mut data = 0;
    loop {
        if *file.get(at)? != 0xFF {
            return None;
        }
        let marker = *file.get(at + 1)?;
        match marker {
            // Filling before a marker.
            0xFF => at += 1,
            // These stand alone.
            0x01 | 0xD0..=0xD7 => at += 2,
            0xC0..=0xCF if ![0xC4, 0xC8, 0xCC].contains(&marker) => {
                let length = part_length(file, at)?;
                let frame = file.get(at + 4..at + 2 + length)?;
                let number = |at: usize| u32::from(frame[at]) << 8 | u32::from(frame[at + 1]);
                if frame.len() < 6 || frame.len() != 6 + 3 * usize::from(frame[5]) {
                    return None;
                }
                let (height, width) = (number(1), number(3));
                size = (width > 0 && height > 0).then_some((frame[0], width, height, frame[5]));
                // Every block of 8 by 8 pixels takes a bit or more, unless the kind of packing
                // has no whole bits.
                let blocks = u64::from(width.div_ceil(8)) * u64::from(height.div_ceil(8));
                least = if marker < 0xC8 { blocks / 8 } else { 1 };
                at += 2 + length;
            }
            0xDA => {
                size?;
                let start = at + 2 + part_length(file, at)?;
                let rest = file.get(start..)?;
                // The data goes on to the next mark. In it, such a byte is followed by zero, and
                // there can be marks to start anew at.
                let mut end = 0;
                loop {
                    end += rest[end..].iter().position(|byte| *byte == 0xFF)?;
                    match rest.get(end + 1)? {
                        0 | 0xD0..=0xD7 => end += 2,
                        0xFF => end += 1,
                        _ => break,
                    }
                }
                data += end as u64;
                at = start + end;
            }
            0xD9 => return size.filter(|_| data > 0 && data >= least),
            _ => {
                at += 2 + part_length(file, at)?;
            }
        }
    }
}

/// The length that a part of a JPEG gives itself, which counts the length.
fn part_length(file: &[u8], at: usize) -> Option<usize> {
    let length = file.get(at + 2..at + 4)?;
    let length = usize::from(length[0]) << 8 | usize::from(length[1]);
    (length >= 2).then_some(length)
}

/// The text of an SVG, unpacked when it is packed.
fn svg_text(file: &[u8]) -> Option<Cow<'_, [u8]>> {
    if !file.starts_with(&[0x1F, 0x8B]) {
        return (file.len() <= LARGEST_SVG).then_some(Cow::Borrowed(file));
    }
    let mut text = Vec::new();
    let most = LARGEST_SVG as u64 + 1;
    flate2::read::GzDecoder::new(file)
        .take(most)
        .read_to_end(&mut text)
        .ok()?;
    // Packed twice, the reader would unpack it again, without this limit.
    let is_packed = text.starts_with(&[0x1F, 0x8B]);
    (text.len() <= LARGEST_SVG && !is_packed).then_some(Cow::Owned(text))
}

/// Whether a picture inside an SVG is small enough and of a kind that holds no other pictures.
fn is_plain_picture(file: &[u8], memory: u64) -> bool {
    ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .ok()
        .and_then(|reader| {
            matches!(
                reader.format(),
                Some(ImageFormat::Png | ImageFormat::Gif | ImageFormat::WebP)
            )
            .then(|| reader.into_dimensions().ok())
            .flatten()
        })
        .or_else(|| jpeg_size(file).map(|(_, width, height, _)| (width, height)))
        .is_some_and(|(width, height)| check_size(width, height, memory).is_ok())
}

fn is_svg(file: &[u8]) -> bool {
    let start = &file[..file.len().min(4096)];
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start);
    file.starts_with(&[0x1F, 0x8B])
        || (start.trim_ascii_start().starts_with(b"<")
            && start
                .windows(4)
                .any(|part| part.eq_ignore_ascii_case(b"<svg")))
}

/// Draws an SVG on black. It cannot load anything: no files, no addresses.
fn draw_svg(file: &[u8], fonts: &mut FontFiles, memory: u64) -> Result<(u32, u32, Vec<u8>)> {
    use resvg::{tiny_skia, usvg};
    let mut options = usvg::Options {
        font_family: "Noto Sans".to_owned(),
        ..usvg::Options::default()
    };
    let text = svg_text(file).ok_or_else(|| {
        Error::bad(format!(
            "it is damaged or has more than {LARGEST_SVG} bytes"
        ))
    })?;
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    // An SVG in an SVG could go on without end, and each could unpack to a great deal.
    let refused = Arc::new(AtomicBool::new(false));
    let resolve = usvg::ImageHrefResolver::default_data_resolver();
    options.image_href_resolver.resolve_data = Box::new({
        let refused = Arc::clone(&refused);
        move |kind, data, options| {
            if is_plain_picture(&data, memory) {
                return resolve(kind, data, options);
            }
            refused.store(true, Ordering::Relaxed);
            None
        }
    });
    let database = options.fontdb_mut();
    for font in fonts.latin() {
        database.load_font_data(font);
    }
    for set in [
        usvg::fontdb::Database::set_serif_family,
        usvg::fontdb::Database::set_sans_serif_family,
        usvg::fontdb::Database::set_monospace_family,
    ] {
        set(database, "Noto Sans");
    }
    let text = std::str::from_utf8(&text)
        .map_err(|_| Error::bad("it is not a usable SVG (it is not in UTF-8)"))?;
    let tree = usvg::Tree::from_str(text, &options)
        .map_err(|error| Error::bad(format!("it is not a usable SVG ({error})")))?;
    if refused.load(Ordering::Relaxed) {
        return Err(Error::bad(
            "it holds a picture that is damaged, too large or an SVG itself",
        ));
    }
    let size = tree.size();
    let (width, height) = (size.width().ceil() as u32, size.height().ceil() as u32);
    check_size(width, height, memory)?;
    let mut canvas =
        tiny_skia::Pixmap::new(width, height).ok_or_else(|| Error::bad("it is too large"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut canvas.as_mut(),
    );
    // Colours are stored multiplied with their opacity, which is how they look on black.
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in canvas.data().as_chunks::<4>().0 {
        pixels.extend(&pixel[..3]);
    }
    Ok((width, height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_size_of_a_jpeg() {
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 80)
            .encode(&[128; 30 * 20 * 3], 30, 20, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        assert_eq!(jpeg_size(&jpeg), Some((8, 30, 20, 3)));
        for length in 0..jpeg.len().min(200) {
            let _ = jpeg_size(&jpeg[..length]);
        }
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn knows_an_svg() {
        assert!(is_svg(
            b"\xEF\xBB\xBF <?xml version='1.0'?><!-- a --><svg/>"
        ));
        assert!(!is_svg(b"<html></html>"));
        assert!(!is_svg(b""));
    }
}
