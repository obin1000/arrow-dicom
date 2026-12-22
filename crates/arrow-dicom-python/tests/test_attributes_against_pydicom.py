"""Request every standard attribute of every sample file, and compare with pydicom."""

import datetime
from collections import Counter

import arrow_dicom
import pyarrow as pa
import pydicom
import pytest
from pydicom._dicom_dict import DicomDictionary
from pydicom.dataelem import RawDataElement
from pydicom.multival import MultiValue
from pydicom.valuerep import DA, TM
from test_against_pydicom import FILES, REFUSED, to_little_endian

BINARY = {"OB", "OD", "OF", "OL", "OV", "OW", "UN", "OB or OW", "US or OW", "US or SS or OW"}
PIXELS = {0x7FE00008, 0x7FE00009, 0x7FE00010}

# How many attributes of a file are not converted, by reason. No other file may have any.
ISSUES = {
    "charset_files/chrArab.dcm": {"unsupported_charset": 1},
    "charset_files/chrGreek.dcm": {"unsupported_charset": 1},
    "charset_files/chrH31.dcm": {"unsupported_charset": 1},
    "charset_files/chrH32.dcm": {"unsupported_charset": 5},
    "charset_files/chrHbrw.dcm": {"unsupported_charset": 1},
    "charset_files/chrI2.dcm": {"unsupported_charset": 1},
    "charset_files/chrJapMulti.dcm": {"unsupported_charset": 3},
    "charset_files/chrJapMultiExplicitIR6.dcm": {"unsupported_charset": 3},
    "charset_files/chrKoreanMulti.dcm": {"unsupported_charset": 4},
    "charset_files/chrRuss.dcm": {"unsupported_charset": 1},
    "charset_files/chrSQEncoding.dcm": {"unsupported_charset": 2},
    "charset_files/chrSQEncoding1.dcm": {"unsupported_charset": 4},
    "charset_files/chrX2.dcm": {"unsupported_charset": 1},
    "test_files/badVR.dcm": {"invalid_value": 1},
    "test_files/J2K_pixelrep_mismatch.dcm": {"unsupported_charset": 9},
    "test_files/rtdose_rle.dcm": {"unexpected_vr": 32},
    "test_files/rtdose_rle_1frame.dcm": {"unexpected_vr": 32},
}


def attributes(ds: pydicom.Dataset, prefix: str = "") -> dict:
    """Map the request for every standard attribute to its raw and its converted element."""
    found = {}
    for tag in sorted(ds.keys()):
        raw = ds.get_item(tag)
        element = ds[tag]
        path = f"{prefix}{int(tag):08X}"
        if isinstance(element.value, pydicom.Sequence):
            if int(tag) in DicomDictionary:
                for i, item in enumerate(element.value):
                    found |= attributes(item, f"{path}[{i}].")
        elif int(tag) in DicomDictionary and int(tag) not in PIXELS:
            found[path] = (raw, element)
    return found


def same(ours, element, raw) -> bool:
    """Whether a value that we return is what pydicom makes of the element."""
    dictionary_vr = DicomDictionary[int(element.tag)][0]
    if dictionary_vr in BINARY:
        assert isinstance(raw, RawDataElement)
        value = raw.value
        return ours == (value if raw.is_little_endian else to_little_endian(value, element.VR))
    theirs = element.value
    theirs = list(theirs) if isinstance(theirs, (list, MultiValue)) else [theirs]
    ours = ours if isinstance(ours, list) else [ours]
    if len(ours) != len(theirs):
        return False
    for a, b in zip(ours, theirs, strict=True):
        if isinstance(a, str):
            assert a == a.rstrip(" \0")
            # pydicom drops empty trailing component groups of names.
            a, b = (str(t).strip(" \0").rstrip("=" if element.VR == "PN" else "") for t in (a, b))
            a, b = a.strip(), b.strip()
        elif isinstance(a, datetime.date):
            b = DA(b)
        elif isinstance(a, datetime.time):
            b = TM(b.replace(":", ""))
        elif a is None:
            b = b or None
        if a != b:
            return False
    return True


@pytest.mark.parametrize("name", [n for n in FILES if n not in REFUSED])
def test_every_standard_attribute(name):
    ds = pydicom.dcmread(FILES[name])
    expected = attributes(ds.file_meta) | attributes(ds)
    table = pa.table(arrow_dicom.read_attributes(FILES[name], list(expected)))
    table.validate(full=True)
    [row] = table.to_pylist()
    assert row["error"] is None
    issues = {i["column"]: i["reason"] for i in row["issues"] or []}
    assert len(issues) == len(row["issues"] or [])
    assert Counter(issues.values()) == ISSUES.get(name, {})
    wrong = {}
    for path, (raw, element) in expected.items():
        if row[path] is not None:
            assert path not in issues
            if not same(row[path], element, raw):
                wrong[path] = (row[path], element)
        elif path not in issues and not element.is_empty and str(element.value).strip(" \0"):
            wrong[path] = ("null without a reason", element)
    assert wrong == {}


def test_all_files_at_once():
    """Every file has its row, in order, and only refused files have an error."""
    columns = {"id": "PatientID", "rows": "Rows"}
    stream = arrow_dicom.read_attributes(FILES.values(), columns, errors="report")
    rows = pa.table(stream).to_pylist()
    assert [r["file"] for r in rows] == [str(p) for p in FILES.values()]
    for name, row in zip(FILES, rows, strict=True):
        if name in REFUSED:
            assert REFUSED[name] in row["error"], name
            assert row["id"] is row["rows"] is row["issues"] is None, name
        else:
            assert row["error"] is None, name


def test_duplicate_has_no_value():
    path = FILES["palettes/winter.dcm"]
    columns = ["SOPInstanceUID", "SOPClassUID"]
    [row] = pa.table(arrow_dicom.read_attributes(path, columns, tolerant=True)).to_pylist()
    assert row["SOPInstanceUID"] is None
    assert row["SOPClassUID"] is not None
    assert row["issues"] == [{"column": "SOPInstanceUID", "reason": "duplicate_tag"}]
