"""The PDF writer: its inverse, and the structure localmail's extractor needs."""
from __future__ import annotations

import hashlib
import re
import unittest

from kbench import pdf


class PdfTest(unittest.TestCase):
    def test_round_trip(self):
        lines = ["INVOICE HB-22914", "Bench top (blackbutt) 2.4 m    AUD 1,860.37", "A back\\slash"]
        self.assertEqual(pdf.text_lines(pdf.write(lines)), lines)

    def test_latin1_empty_and_unbalanced_lines_round_trip(self):
        lines = ["Caf\u00e9 M\u00fcller", "", "a) Tj T* (b", "ends in a backslash \\", "endstream"]
        self.assertEqual(pdf.text_lines(pdf.write(lines)), lines)

    def test_many_lines_make_many_pages_and_still_round_trip(self):
        lines = [f"Line {i}  AUD {i}.37" for i in range(130)]
        data = pdf.write(lines, lines_per_page=48)
        self.assertEqual(data.count(b"/Type /Page "), 3)
        self.assertIn(b"/Count 3 ", data)
        self.assertEqual(pdf.text_lines(data), lines)

    def test_no_lines_still_make_one_page(self):
        data = pdf.write([])
        self.assertEqual(data.count(b"/Type /Page "), 1)
        self.assertEqual(pdf.text_lines(data), [])

    def test_structure_localmail_needs(self):
        data = pdf.write(["x"])
        self.assertTrue(data.startswith(b"%PDF-1.4\n"))
        self.assertIn(b"/BaseFont /Helvetica", data)
        self.assertIn(b"/Resources << /Font", data)
        self.assertNotIn(b"/Filter", data)
        self.assertIn(b"/Root 1 0 R", data)
        off = int(data.rsplit(b"startxref\n", 1)[1].split(b"\n")[0])
        self.assertTrue(data[off:].startswith(b"xref\n"))

    def test_every_offset_and_stream_length_is_correct(self):
        data = pdf.write([f"Line {i}" for i in range(100)])
        xref = data[data.index(b"\nxref\n") + 1:]
        offsets = [int(o) for o in re.findall(rb"(\d{10}) 00000 n \n", xref)]
        self.assertEqual(len(offsets), 9)  # catalog, pages, font, 3 x (page, content)
        for number, off in enumerate(offsets, 1):
            self.assertTrue(data[off:].startswith(b"%d 0 obj\n" % number), number)
        streams = re.findall(rb"<< /Length (\d+) >>\nstream\n(.*?)\nendstream", data, re.S)
        self.assertEqual(len(streams), 3)
        for length, body in streams:
            self.assertEqual(int(length), len(body))

    def test_the_written_bytes_are_pinned(self):
        # The same on every Python version and host; a change here changes every generated world.
        data = pdf.write(["INVOICE HB-22914", "Total AUD 1,860.37"])
        self.assertEqual(hashlib.sha256(data).hexdigest(), "9d2c8292df7870c5e0c1ed8ffcd076d4998d5f49d63682066a663c2e87151551")

    def test_non_latin1_is_refused(self):
        with self.assertRaises(ValueError):
            pdf.write(["snowman \u2603"])

    def test_a_line_break_inside_a_line_is_refused(self):
        for line in ("a\nb", "a\rb"):
            with self.assertRaises(ValueError):
                pdf.write([line])
