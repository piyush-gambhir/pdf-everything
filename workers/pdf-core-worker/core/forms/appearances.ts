import {
  defaultTextFieldAppearanceProvider,
  PDFHexString,
  PDFTextField,
  type PDFFont,
  type PDFForm,
} from 'pdf-lib';

/**
 * To wrap a line, pdf-lib encodes and measures the whole rest of the paragraph, then retries one
 * word shorter until it fits. This view of a font measures a paragraph once and answers those
 * retries, which are all slices of it, from running totals.
 */
export function createWrappingFont(font: PDFFont): PDFFont {
  // Advance of a character including its kerning with the next one, in 1/1000 of the font size.
  // These are whole numbers for the standard fonts, so sums and differences of them are exact.
  const advances = new Map<string, number>();
  const advance = (pair: string): number => {
    let width = advances.get(pair);
    if (width === undefined) {
      width = font.widthOfTextAtSize(pair, 1000);
      if (pair.length > 1) width -= font.widthOfTextAtSize(pair.slice(1), 1000);
      advances.set(pair, width);
    }
    return width;
  };

  let paragraph = '';
  let hex = '';
  let offsets = [0]; // offsets[i]: where character i starts
  let start = 0; // where the text still to be wrapped starts in the paragraph
  let lastText = '';
  let lastWidth = 0;

  const isAt = (text: string, index: number) =>
    index >= 0 && paragraph.slice(index, index + text.length) === text;

  const wrapping: PDFFont = Object.create(font);

  wrapping.encodeText = (text) => {
    if (!isAt(text, start)) {
      start = paragraph.length - text.length;
      if (!isAt(text, start)) {
        const encoded = font.encodeText(text);
        // Slicing relies on one byte per character, which holds for the standard fonts.
        if (encoded.asString().length !== text.length * 2) return encoded;
        paragraph = text;
        hex = encoded.asString();
        start = 0;
        offsets = [0];
        for (let i = 0; i < text.length; i++) {
          offsets.push(offsets[i]! + advance(text.slice(i, i + 2)));
        }
      }
    }
    const end = start + text.length;
    lastText = text;
    // The last character has nothing after it to kern with.
    lastWidth = text ? offsets[end - 1]! - offsets[start]! + advance(text.slice(-1)) : 0;
    return PDFHexString.of(hex.slice(start * 2, end * 2));
  };

  wrapping.widthOfTextAtSize = (text, size) =>
    text === lastText ? lastWidth * (size / 1000) : font.widthOfTextAtSize(text, size);

  return wrapping;
}

/**
 * Same result as form.updateFieldAppearances(), which save() and flatten() run themselves, but
 * without its very slow wrapping of long multiline text. Call it before either of them.
 */
export function updateFieldAppearances(form: PDFForm): void {
  const font = form.getDefaultFont();
  const wrappingFont = createWrappingFont(font);

  for (const field of form.getFields()) {
    if (!field.needsAppearancesUpdate()) continue;
    if (field instanceof PDFTextField && field.isMultiline()) {
      field.updateAppearances(font, (textField, widget) =>
        defaultTextFieldAppearanceProvider(textField, widget, wrappingFont),
      );
    } else {
      field.defaultUpdateAppearances(font);
    }
  }
}
