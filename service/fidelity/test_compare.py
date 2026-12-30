#!/usr/bin/env python3
"""Shows that the comparison can fail: small faults in a PDF that a reader would mind.

    test_compare.py

Each fault is put into a copy of a reference, whose text stays as it was, and must be found. A copy
without a fault must pass.
"""

import io
import unittest
from pathlib import Path

import numpy as np
import pypdfium2 as pdfium
import pypdfium2.raw as pdfium_c
import zxingcpp
from compare import SCALE, Page, compare, is_joined, problems
from PIL import Image

HERE = Path(__file__).parent
TOTAL = "₹70,460.00"
NAME = "Question"
CODE = "FOR-10709"


def reference(name: str) -> bytes:
    return (HERE / "references" / f"{name}.pdf").read_bytes()


def find(page: Page, text: str) -> tuple:
    """The box of the first place where letters follow each other, from the top left."""
    letters = "".join(letter[0] for letter in page.letters)
    at = letters.index(text)
    boxes = [letter[3] for letter in page.letters[at : at + len(text)]]
    return (
        min(box[0] for box in boxes),
        min(box[1] for box in boxes),
        max(box[2] for box in boxes),
        max(box[3] for box in boxes),
    )


class Copy:
    """The first page of a reference that a fault is put into."""

    def __init__(self, name: str):
        self.before = reference(name)
        self.pdf = pdfium.PdfDocument(self.before)
        self.page = self.pdf[0]
        self.seen = Page(self.page)

    def cover(self, box) -> None:
        left, top, right, bottom = box
        path = pdfium_c.FPDFPageObj_CreateNewRect(
            left - 0.5, self.seen.height - bottom - 0.5, right - left + 1, bottom - top + 1
        )
        ground = self.pixels(box)[0, 0]
        pdfium_c.FPDFPageObj_SetFillColor(path, *(int(one) for one in ground), 255)
        pdfium_c.FPDFPath_SetDrawMode(path, pdfium_c.FPDF_FILLMODE_ALTERNATE, False)
        pdfium_c.FPDFPage_InsertObject(self.page, path)

    def pixels(self, box) -> np.ndarray:
        left, top, right, bottom = (int(round(side * SCALE)) for side in box)
        return np.asarray(self.seen.image)[top - 1 : bottom + 1, left - 1 : right + 1]

    def draw(self, over, other) -> None:
        """Shows one letter where another one is. The text of the file still has the first one."""
        self.cover(over)
        picture = Image.fromarray(self.pixels(other))
        image = pdfium.PdfImage.new(self.pdf)
        image.set_bitmap(pdfium.PdfBitmap.from_pil(picture))
        left, _, _, bottom = over
        image.set_matrix(
            pdfium.PdfMatrix(
                picture.width / SCALE, 0, 0, picture.height / SCALE, left, self.seen.height - bottom
            )
        )
        self.page.insert_obj(image)

    def faults(self) -> list[str]:
        self.page.gen_content()
        out = io.BytesIO()
        self.pdf.save(out)
        return problems(compare(self.before, out.getvalue()))


class Faults(unittest.TestCase):
    invoice = "tax-invoice-one-tax"
    ticket = "ticket-one-code"

    def test_a_copy_without_a_fault_passes(self):
        for name in (self.invoice, self.ticket):
            self.assertEqual(Copy(name).faults(), [])

    def test_a_hidden_total(self):
        copy = Copy(self.invoice)
        copy.cover(find(copy.seen, TOTAL))
        self.assertTrue(copy.faults())

    def test_another_digit(self):
        # Digits of the same width and size, the most alike ones too.
        for first, second in ((3, 1), (4, 3), (5, 3), (1, 4)):
            copy = Copy(self.invoice)
            letters = "".join(letter[0] for letter in copy.seen.letters)
            at = letters.index(TOTAL)
            total = [letter[3] for letter in copy.seen.letters[at : at + len(TOTAL)]]
            if TOTAL[first] == TOTAL[second]:
                continue
            copy.draw(total[first], total[second])
            self.assertTrue(copy.faults(), f"{TOTAL[second]} for {TOTAL[first]}")

    def test_another_letter_in_a_name(self):
        copy = Copy(self.ticket)
        name = find(copy.seen, NAME)
        first = next(one for one in copy.seen.letters if one[3][0] == name[0] and one[3][3] <= name[3])
        size = first[3][3] - first[3][1]
        other = next(
            one
            for one in copy.seen.letters
            if one[0].isalpha() and one[0] != first[0] and abs(one[3][3] - one[3][1] - size) < 0.5
        )
        copy.draw(first[3], other[3])
        self.assertTrue(copy.faults())

    def test_a_lost_logo(self):
        for name in (self.invoice, self.ticket):
            copy = Copy(name)
            image = next(copy.page.get_objects(filter=[pdfium_c.FPDF_PAGEOBJ_IMAGE], max_depth=1), None)
            if image is None:
                left, bottom, right, top = copy.seen.images[0]
                copy.cover((left, copy.seen.height - top, right, copy.seen.height - bottom))
            else:
                copy.page.remove_obj(image)
            self.assertTrue(copy.faults(), name)

    def test_a_hidden_ticket_code(self):
        copy = Copy(self.ticket)
        copy.cover(find(copy.seen, CODE))
        self.assertTrue(copy.faults())

    def test_every_word_of_an_invoice(self):
        """None of its words can go without a word about it."""
        for number, word in enumerate(Copy(self.invoice).seen.words()):
            copy = Copy(self.invoice)
            copy.cover(
                (
                    min(letter[3][0] for letter in word),
                    min(letter[3][1] for letter in word),
                    max(letter[3][2] for letter in word),
                    max(letter[3][3] for letter in word),
                )
            )
            self.assertTrue(copy.faults(), f"{number}: {''.join(letter[0] for letter in word)}")

    def test_a_code_that_says_something_else(self):
        """The digits below a code would not show it, and a scanner reads only the code."""

        def page(kind, text) -> bytes:
            code = zxingcpp.create_barcode(text, getattr(zxingcpp.BarcodeFormat, kind))
            picture = Image.fromarray(np.asarray(code.to_image(scale=4))).convert("RGB")
            pdf = pdfium.PdfDocument.new()
            sheet = pdf.new_page(600, 300)
            image = pdfium.PdfImage.new(pdf)
            image.set_bitmap(pdfium.PdfBitmap.from_pil(picture))
            image.set_matrix(pdfium.PdfMatrix(picture.width / 2, 0, 0, picture.height / 2, 20, 20))
            sheet.insert_obj(image)
            sheet.gen_content()
            out = io.BytesIO()
            pdf.save(out)
            return out.getvalue()

        for kind in ("QRCode", "Code128", "PDF417"):
            right, wrong = page(kind, "TICKET-0040711"), page(kind, "TICKET-0040712")
            self.assertEqual(problems(compare(right, right)), [], kind)
            found = compare(right, wrong)
            self.assertTrue(found["codes"], kind)
            self.assertTrue(problems(found), kind)

    def test_another_letter_in_a_hindi_name(self):
        copy = Copy("tax-invoice-hindi-name")
        letters = [one for one in copy.seen.letters if is_joined(one[0])]
        self.assertGreater(len(letters), 4)
        wide = [one for one in letters if one[3][2] - one[3][0] > 3]
        first = wide[0]
        other = next(one for one in wide if one[0] != first[0])
        copy.draw(first[3], other[3])
        self.assertTrue(copy.faults())
        gone = Copy("tax-invoice-hindi-name")
        gone.cover(wide[-1][3])
        self.assertTrue(gone.faults())
        self.assertEqual(Copy("tax-invoice-hindi-name").faults(), [])

    def test_letters_outside_the_basic_plane_are_read(self):
        letters = {letter[0] for letter in Page(pdfium.PdfDocument(reference("case-emoji"))[0]).letters}
        self.assertTrue(any(ord(letter) > 0xFFFF for letter in letters), letters)


if __name__ == "__main__":
    unittest.main()
