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

    def test_a_From_line_made_by_transfer_encoding_is_refused(self):
        # Quoted-printable wraps this long line just before "From ".
        with self.assertRaises(ValueError):
            mbox.render(msg(body="x" * 77 + "From here \u00e9\n"))

    def test_a_time_that_is_not_utc_is_refused(self):
        for when in (datetime(2026, 11, 2, 12, 30), WHEN.astimezone(timezone(timedelta(hours=11)))):
            with self.assertRaises(ValueError):
                mbox.render(msg(when=when))

    def test_python_reads_back_what_was_written(self):
        document = pdf.write(["INVOICE HB-22914"])
        messages = [msg(), msg(box="sent", message_id="<a2@bench.example.org>", subject="Invoice",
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
        parts = [p for p in read[1].walk() if p.get_filename() == "invoice.pdf"]
        self.assertEqual([p.get_payload(decode=True) for p in parts], [document])
        self.assertEqual(parts[0].get_content_type(), "application/pdf")
