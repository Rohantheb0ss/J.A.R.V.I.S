"""Read-only PDF worker for the Windows document adapter."""

import io
import json
import sys


def extract():
    if len(sys.argv) == 2:
        # The Rust launcher passes the selected venv's package directory.
        # Add it after the standard library without running .pth files.
        sys.path.append(sys.argv[1])
    try:
        from pypdf import PdfReader
    except ImportError:
        return b"U"

    try:
        source = sys.stdin.buffer.read(12 * 1024 * 1024 + 1)
        if len(source) > 12 * 1024 * 1024:
            return b"L"
        pdf = PdfReader(io.BytesIO(source), strict=True)
        if pdf.is_encrypted:
            return b"P"
        if len(pdf.pages) > 1000:
            return b"L"

    except Exception:
        return b"E"

    try:
        pages = []
        size = 0
        for page in pdf.pages:
            text = page.extract_text(extraction_mode="layout", layout_mode_strip_rotated=False)
            if not text.strip():
                text = page.extract_text()
            size += len(text.encode("utf-8"))
            if size > 2 * 1024 * 1024:
                return b"L"
            pages.append(text)
        return json.dumps(pages, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    except Exception:
        return b"T"


sys.stdout.buffer.write(extract())
