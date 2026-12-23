"""The mbox writer: the bytes localmail's importer needs, the same on every run."""
from __future__ import annotations

import email.utils
import hashlib
import mailbox
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path

from kbench import mbox, pdf

WHEN = datetime(2026, 11, 2, 12, 30, tzinfo=timezone.utc)


def msg(**kw):
    return mbox.Message(**{**dict(
        box="inbox", message_id="<a1@bench.example.org>",
        sender="Mira Costa <mira@costa.example.com>", to="Robin Vale <robin@vale.example.org>",
        subject="Hello", when=WHEN, body="First line.\nSecond line.\n"), **kw})


class MboxTest(unittest.TestCase):
    def test_envelope_is_utc_asctime_ninety_seconds_after_date(self):
        self.assertTrue(mbox.render(msg()).startswith(
            b"From sender@example.com Mon Nov 02 12:31:30 2026\n"))

    def test_render_is_byte_identical_and_boundary_is_derived(self):
        m = msg(attachments=(("invoice.pdf", pdf.write(["x"])),))
        self.assertEqual(mbox.render(m), mbox.render(m))
        self.assertIn(b"kb" + hashlib.sha256(m.message_id.encode()).hexdigest()[:24].encode(), mbox.render(m))
        self.assertNotIn(b"\r", mbox.render(m))

    def test_a_body_line_starting_with_From_is_refused(self):
        with self.assertRaises(ValueError):
            mbox.render(msg(body="Hi.\nFrom the harbour you can see it.\n"))

    def test_a_header_that_would_need_encoding_or_folding_is_refused(self):
        for field in ("message_id", "sender", "to", "subject"):
            for value in ("Zo\u00eb", "a\nBcc: x@example.com", "a\rb", "x" * 998):
                with self.subTest(field=field, value=value[:20]):
                    with self.assertRaises(ValueError):
                        mbox.render(msg(**{field: value}))

    def test_an_attachment_name_that_cannot_be_quoted_verbatim_is_refused(self):
        for name in ("Zo\u00eb.pdf", "a\nb.pdf", "a\rb.pdf", 'a"b.pdf', "a\\b.pdf", "x" * 998):
            with self.subTest(name=name[:20]):
                with self.assertRaises(ValueError):
                    mbox.render(msg(attachments=((name, b"x"),)))

    def test_a_body_line_over_998_bytes_or_with_a_CR_is_refused(self):
        mbox.render(msg(body="x" * 998 + "\n"))
        for body in ("x" * 999 + "\n", "\u00e9" * 500, "a\r\nb\n"):
            with self.subTest(body=body[:20]):
                with self.assertRaises(ValueError):
                    mbox.render(msg(body=body))

    def test_the_rendered_bytes_are_pinned(self):
        # The same on every Python version and host; a change here changes every generated world.
        sample = msg(body="Bench top, blackbutt.\nCaf\u00e9 M\u00fcller.\n",
                     attachments=(("note.pdf", b"%PDF-1.4\n" + bytes(range(256))),))
        self.assertEqual(hashlib.sha256(mbox.render(sample)).hexdigest(), "773caed48fc93e0cba26e70c689a1071afceb2399bd4ceecf54c2c0625031df9")

    def test_a_time_that_is_not_utc_is_refused(self):
        for when in (datetime(2026, 11, 2, 12, 30), WHEN.astimezone(timezone(timedelta(hours=11)))):
            with self.assertRaises(ValueError):
                mbox.render(msg(when=when))

    def test_python_reads_back_what_was_written(self):
        document = pdf.write(["INVOICE HB-22914"])
        body = "Caf\u00e9 M\u00fcller.\nSecond line.\n"
        messages = [msg(body=body),
                    msg(box="sent", message_id="<a2@bench.example.org>", subject="Invoice", body=body,
                        attachments=(("invoice.pdf", document),))]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "inbox.mbox"
            self.assertEqual(mbox.write_box(messages, path), 2)
            self.assertEqual(path.read_bytes(), b"".join(mbox.render(m) + b"\n" for m in messages))
            box = mailbox.mbox(str(path), create=False)
            try:
                read = list(box)
            finally:
                box.close()
        self.assertEqual(len(read), 2)
        self.assertEqual([m["Subject"] for m in read], ["Hello", "Invoice"])
        self.assertEqual([m["Date"] for m in read], [email.utils.format_datetime(WHEN)] * 2)
        self.assertEqual([m["Message-ID"] for m in read], [m.message_id for m in messages])
        self.assertEqual(read[0].get_payload(decode=True).decode("utf-8"), body)
        text, attached = read[1].get_payload()
        self.assertEqual(text.get_payload(decode=True).decode("utf-8"), body)
        self.assertEqual(attached.get_filename(), "invoice.pdf")
        self.assertEqual(attached.get_content_type(), "application/pdf")
        self.assertEqual(attached.get_payload(decode=True), document)
        self.assertEqual([m.defects for m in read] + [text.defects, attached.defects], [[]] * 4)
