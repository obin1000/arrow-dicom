"""Compare docs/CONFORMANCE.md with what the reader does."""

import re
import struct
from pathlib import Path

import arrow_dicom
import pyarrow as pa
from conftest import explicit
from pydicom._uid_dict import UID_dictionary

CONFORMANCE = Path(__file__).parents[3] / "docs" / "CONFORMANCE.md"


def is_refused(uid: str, path: Path) -> bool:
    value = uid.encode() + b"\0" * (len(uid) % 2)
    syntax = explicit(0x00020010, b"UI", value)
    length = explicit(0x00020000, b"UL", struct.pack("<I", len(syntax)))
    path.write_bytes(b"\0" * 128 + b"DICM" + length + syntax)
    try:
        pa.table(arrow_dicom.read(path))
    except Exception as error:
        assert "is not supported" in str(error)
        return True
    return False


def test_refused_transfer_syntaxes_are_documented(tmp_path):
    syntaxes = [uid for uid, entry in UID_dictionary.items() if "Transfer Syntax" in entry[1]]
    assert len(syntaxes) > 50
    refused = {uid for uid in syntaxes if is_refused(uid, tmp_path / "file.dcm")}
    documented = re.findall(r"^\| `([\d.]+)` \|", CONFORMANCE.read_text("utf-8"), re.M)
    assert refused == set(documented)
    # A private transfer syntax, which does not say how the file is encoded.
    assert is_refused("1.2.840.113619.5.2", tmp_path / "file.dcm")
