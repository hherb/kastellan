"""A minimal text-only PDF writer, and the inverse of exactly what it writes.

The layout is what localmail's extractor was seen to accept: PDF 1.4, one
uncompressed content stream per A4 page, Helvetica named in every page's
resources, and a correct cross-reference table. The same lines give the same
bytes: there are no dates, ids or compression in the file.

Objects are numbered: 1 catalog, 2 page tree, 3 font, then a page and its
content stream for each page.
"""
from __future__ import annotations

import re

LINES_PER_PAGE = 48

_FIRST_PAGE_OBJECT = 4
# One shown line, as `_content` writes it. Nothing else in the file has this shape.
_SHOWN_LINE = re.compile(rb"^\((.*)\) Tj T\*$", re.MULTILINE)


def _escape(line: str) -> bytes:
    if "\n" in line or "\r" in line:
        raise ValueError("a PDF line cannot contain a line break: {!r}".format(line))
    try:
        raw = line.encode("latin-1")
    except UnicodeEncodeError:
        raise ValueError("a PDF line must be Latin-1: {!r}".format(line)) from None
    return raw.replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")


def _content(lines: list) -> bytes:
    """The content stream object of one page: 14 pt leading, from the top left."""
    shown = b"".join(b"(" + _escape(line) + b") Tj T*\n" for line in lines)
    stream = b"BT /F1 11 Tf 14 TL 50 790 Td\n" + shown + b"ET"
    return b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream"


def write(lines: list, lines_per_page: int = LINES_PER_PAGE) -> bytes:
    """A PDF showing `lines` in order. No lines still makes one (empty) page."""
    if lines_per_page < 1:
        raise ValueError("lines_per_page must be at least 1, got {}".format(lines_per_page))
    pages = [lines[i:i + lines_per_page] for i in range(0, len(lines), lines_per_page)] or [[]]
    page_numbers = [_FIRST_PAGE_OBJECT + 2 * i for i in range(len(pages))]

    kids = b" ".join(b"%d 0 R" % n for n in page_numbers)
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [" + kids + b"] /Count %d >>" % len(pages),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    ]
    for number, page in zip(page_numbers, pages):
        objects.append(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] "
            b"/Resources << /Font << /F1 3 0 R >> >> /Contents %d 0 R >>" % (number + 1))
        objects.append(_content(page))

    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % number + body + b"\nendobj\n"

    xref = len(out)
    size = len(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
    return bytes(out)


def text_lines(data: bytes) -> list:
    """The lines a PDF made by `write` shows. Not a general PDF reader."""
    return [re.sub(rb"\\(.)", rb"\1", shown).decode("latin-1") for shown in _SHOWN_LINE.findall(data)]
