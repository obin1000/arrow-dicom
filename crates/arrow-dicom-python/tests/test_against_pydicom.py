"""Compare every element with pydicom, an independent implementation.

Uses the files that ship inside the pydicom package, so no network is needed.
"""

from pathlib import Path

import arrow_dicom
import pyarrow as pa
import pyarrow.compute as pc
import pydicom
import pytest
from pydicom.dataelem import RawDataElement

DATA = Path(pydicom.__file__).parent / "data"
IGNORED = {".py", ".pyc", ".json", ".txt", ".md", ".dump", ".gz", ".icc"}
FILES = {
    p.relative_to(DATA).as_posix(): p
    for p in sorted(DATA.rglob("*"))
    if p.is_file() and p.suffix not in IGNORED and p.name != "README"
}

# Files this reader refuses by default, and the reason it must give. Accepting one of
# these, or refusing any other file, is a change in behaviour to be reviewed.
REFUSED = {
    "palettes/winter.dcm": "out of order",
    "test_files/ExplVR_BigEndNoMeta.dcm": "no DICM marker",
    "test_files/ExplVR_LitEndNoMeta.dcm": "no DICM marker",
    "test_files/MR_truncated.dcm": "truncated",
    "test_files/SC_rgb_jpeg.dcm": "unknown value representation",
    "test_files/dicomdirtests/DICOMDIR-nooffset": "truncated",
    "test_files/image_dfl.dcm": "is not supported",
    "test_files/meta_missing_tsyntax.dcm": "no transfer syntax",
    "test_files/nested_priv_SQ.dcm": "invalid length",
    "test_files/no_meta.dcm": "no DICM marker",
    "test_files/no_meta_group_length.dcm": "group length",
    "test_files/rtplan_truncated.dcm": "truncated",
    "test_files/rtstruct.dcm": "no DICM marker",
}

# Those of them that tolerant mode reads, and what it must record. The others
# are truncated, or have an encoding that is unsupported or in doubt.
NO_HEADER = ["missing_preamble", "missing_file_meta", "missing_transfer_syntax"]
TOLERATED = {
    "palettes/winter.dcm": {"00080018": ["duplicate_tag"]},
    "test_files/ExplVR_BigEndNoMeta.dcm": {"00080005": NO_HEADER},
    "test_files/ExplVR_LitEndNoMeta.dcm": {"00080005": NO_HEADER},
    "test_files/nested_priv_SQ.dcm": {"00010001[0].00010002": ["odd_length"]},
    "test_files/no_meta_group_length.dcm": {"00020001": ["missing_meta_group_length"]},
    "test_files/rtstruct.dcm": {"00080005": NO_HEADER},
}

WORD_SIZE = {
    **dict.fromkeys(["AT", "OW", "SS", "US", "US or SS", "US or OW"], 2),
    **dict.fromkeys(["FL", "OF", "OL", "SL", "UL"], 4),
    **dict.fromkeys(["FD", "OD", "OV", "SV", "UV"], 8),
}


def to_little_endian(value: bytes, vr: str) -> bytes:
    size = WORD_SIZE.get(vr, 1)
    return b"".join(value[i : i + size][::-1] for i in range(0, len(value), size))


def expected_rows(ds: pydicom.Dataset, rows: dict, prefix: str = "") -> dict:
    """Map path to (raw element, VR pydicom settles on), or None for sequences."""
    for tag in sorted(ds.keys()):
        path = f"{prefix}{int(tag):08X}"
        raw = ds.get_item(tag)
        if isinstance(raw, RawDataElement) and raw.length != 0xFFFFFFFF and raw.VR != "SQ":
            value = ds[tag].value if raw.VR is None else None
            if not isinstance(value, pydicom.Sequence):
                rows[path] = (raw, ds[tag].VR)
                continue
        element = ds[tag]
        rows[path] = None
        if isinstance(element.value, pydicom.Sequence):
            for i, item in enumerate(element.value):
                expected_rows(item, rows, f"{path}[{i}].")
    return rows


def compare_with_pydicom(path: Path, tolerant: bool) -> dict:
    ds = pydicom.dcmread(path, force=tolerant)
    expected = {
        **expected_rows(ds.file_meta, {}),
        **expected_rows(ds, {}),
    }
    table = pa.table(arrow_dicom.read_elements(path, include_pixel_data=True, tolerant=tolerant))
    table.validate(full=True)
    # Of duplicated elements, both this and pydicom keep the last.
    actual = {r["path"]: r for r in table.to_pylist() if not r["path"].endswith("]")}

    # pydicom drops group length elements from the main data set.
    group_lengths = {p for p in actual if p.endswith("0000") and p not in expected}
    assert list(actual.keys() - group_lengths ^ expected.keys()) == []

    compared = 0
    for key, element in expected.items():
        if element is None:
            continue
        raw, vr = element
        row = actual[key]
        value = raw.value or b""
        if not raw.is_little_endian:
            value = to_little_endian(value, row["vr"])
        assert row["value"] == value, key
        assert row["length"] == raw.length, key
        if not raw.is_implicit_VR:
            assert row["vr"] == raw.VR, key
        elif row["tag"] >> 16 & 1 == 0 and " or " not in row["vr"] + vr:
            assert row["vr"] == vr, key
        compared += 1
    assert compared > 0
    return {path: r["deviations"] for path, r in actual.items() if r["deviations"]}


@pytest.mark.parametrize("name", [n for n in FILES if n not in REFUSED])
def test_same_elements_and_bytes(name):
    assert compare_with_pydicom(FILES[name], tolerant=False) == {}


@pytest.mark.parametrize("name", TOLERATED)
def test_tolerant_mode_agrees_with_pydicom(name):
    assert compare_with_pydicom(FILES[name], tolerant=True) == TOLERATED[name]


@pytest.mark.parametrize("name", [n for n in FILES if n not in REFUSED])
def test_encoding_is_found_without_header(name, tmp_path):
    """Cut off everything before the data set: the content must not change."""
    table = pa.table(arrow_dicom.read_elements(FILES[name], include_pixel_data=True))
    # Tolerance makes no difference to the file as it is.
    options = {"include_pixel_data": True, "tolerant": True}
    assert pa.table(arrow_dicom.read_elements(FILES[name], **options)).equals(table)

    main = table.filter(pc.greater_equal(table["tag"], 0x00030000))
    if main.num_rows == 0:
        pytest.skip("no data set")
    bare = tmp_path / "bare.dcm"
    bare.write_bytes(FILES[name].read_bytes()[main["offset"][0].as_py() :])
    encapsulated = pc.any(pc.match_substring(main["path"], "7FE00010[")).as_py()
    if encapsulated or main["tag"][0].as_py() >> 16 != 8:
        with pytest.raises(Exception, match="encoding|no DICM marker"):
            pa.table(arrow_dicom.read_elements(bare, **options))
        return
    found = pa.table(arrow_dicom.read_elements(bare, **options))
    columns = ["path", "depth", "tag", "vr", "keyword", "length", "value", "text", "text_status"]
    assert found.select(columns).equals(main.select(columns))
    assert found["deviations"][0].as_py() == NO_HEADER
    assert found["deviations"].null_count == found.num_rows - 1


@pytest.mark.parametrize("name", [n for n in FILES if n not in REFUSED])
def test_same_text(name):
    path = FILES[name]
    ds = pydicom.dcmread(path)
    for row in pa.table(arrow_dicom.read_elements(path)).to_pylist():
        if row["text_status"] != "ok" or "[" in row["path"] or row["tag"] >> 16 == 2:
            continue
        if row["tag"] not in ds or row["vr"] in {"DS", "IS", "UN"}:
            continue
        value = ds[row["tag"]].value
        if row["vr"] == "PN":
            # pydicom drops empty trailing component groups.
            row["text"] = row["text"].rstrip("=")
        values = value if isinstance(value, pydicom.multival.MultiValue) else [value]
        text = "\\".join("" if v is None else str(v) for v in values)
        pieces = [t.strip(" \0") for t in row["text"].split("\\")]
        assert pieces == [t.strip(" \0") for t in text.split("\\")], row["path"]


@pytest.mark.parametrize("name", REFUSED)
def test_refused_for_the_right_reason(name):
    with pytest.raises(Exception, match=REFUSED[name]):
        pa.table(arrow_dicom.read_elements(FILES[name]))
    if name not in TOLERATED:
        # Tolerant mode words this one differently: it looked for an encoding.
        reason = "encoding" if name.endswith("meta_missing_tsyntax.dcm") else REFUSED[name]
        with pytest.raises(Exception, match=reason):
            pa.table(arrow_dicom.read_elements(FILES[name], tolerant=True))
