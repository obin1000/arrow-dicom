"""The Python interface, and its hand-over to Arrow consumers."""

import arrow_dicom
import polars as pl
import pyarrow as pa
import pytest


def test_pyarrow(make_file):
    table = pa.table(arrow_dicom.read_elements(make_file("a.dcm")))
    table.validate(full=True)
    assert table["tag"].to_pylist() == [0x00020000, 0x00020010, 0x00100010]
    assert table["text"].to_pylist()[-1] == "Doe^Jane"


def test_polars_reads_several_files(make_file):
    paths = [make_file("a.dcm", b"A^A "), make_file("b.dcm", b"B^B ")]
    frame = pl.DataFrame(arrow_dicom.read_elements(paths))
    names = frame.filter(pl.col("keyword") == "PatientName")["text"].to_list()
    assert names == ["A^A", "B^B"]


def test_deviations_are_refused_or_recorded(make_file):
    path = make_file("odd.dcm", b"Doe")
    with pytest.raises(Exception, match="invalid length 3"):
        pa.table(arrow_dicom.read_elements(path))
    frame = pl.DataFrame(arrow_dicom.read_elements(path, tolerant=True))
    odd = frame.filter(pl.col("deviations").is_not_null())
    assert odd.select("keyword", "text", "deviations").rows() == [
        ("PatientName", "Doe", ["odd_length"])
    ]


def test_schema_is_known_without_reading():
    schema = pa.schema(arrow_dicom.read_elements("does-not-exist.dcm"))
    assert schema.field("value").type == pa.large_binary()


def test_unreadable_file_is_reported_by_name(make_file, tmp_path):
    broken = tmp_path / "broken.dcm"
    broken.write_bytes(make_file("a.dcm").read_bytes()[:-1])
    with pytest.raises(Exception, match=r"broken\.dcm.*truncated"):
        pa.table(arrow_dicom.read_elements([make_file("a.dcm"), broken]))


def test_stream_can_only_be_consumed_once(make_file):
    stream = arrow_dicom.read_elements(make_file("a.dcm"))
    pa.table(stream)
    with pytest.raises(ValueError, match="already been consumed"):
        pa.table(stream)


def test_attributes_as_table(make_file):
    paths = [make_file("a.dcm", b"A^A "), make_file("b.dcm", b"B^B ")]
    frame = pl.DataFrame(arrow_dicom.read_attributes(paths, ["PatientName", "Rows"]))
    assert frame.columns == ["file", "PatientName", "Rows", "issues", "error"]
    assert frame["PatientName"].to_list() == ["A^A", "B^B"]
    assert frame["Rows"].dtype == pl.UInt16
    assert frame["file"].to_list() == [str(p) for p in paths]


@pytest.mark.parametrize(
    ("columns", "names"),
    [
        ("PatientName", ["PatientName"]),
        (["00100010"], ["00100010"]),
        ({"name": "PatientName", "again": "00100010"}, ["name", "again"]),
        ([], []),
    ],
)
def test_ways_to_choose_columns(make_file, columns, names):
    table = pa.table(arrow_dicom.read_attributes(make_file("a.dcm"), columns))
    assert table.column_names == ["file", *names, "issues", "error"]
    assert all(table[name].to_pylist() == ["Doe^Jane"] for name in names)


@pytest.mark.parametrize(
    ("columns", "message"),
    [
        (["PatientNam"], '"PatientNam": not a keyword'),
        (["PatientID", "PatientID"], '"PatientID": the name is used more than once'),
        ({"file": "PatientID"}, '"file": the name is used'),
        (["ReferencedImageSequence.ReferencedSOPInstanceUID"], "needs an item number"),
        (["PixelData"], "pixel data"),
    ],
)
def test_wrong_columns_are_refused_at_once(columns, message):
    with pytest.raises(ValueError, match=message):
        arrow_dicom.read_attributes("does-not-exist.dcm", columns)


def test_errors_are_raised_or_reported(make_file):
    paths = [make_file("a.dcm"), make_file("odd.dcm", b"Doe"), make_file("c.dcm")]
    with pytest.raises(Exception, match=r"odd\.dcm.*invalid length 3"):
        pa.table(arrow_dicom.read_attributes(paths, ["PatientName"]))
    table = pa.table(arrow_dicom.read_attributes(paths, ["PatientName"], errors="report"))
    assert table["PatientName"].to_pylist() == ["Doe^Jane", None, "Doe^Jane"]
    assert [e and "invalid length 3" in e for e in table["error"].to_pylist()] == [None, True, None]
    table = pa.table(arrow_dicom.read_attributes(paths[1], ["PatientName"], tolerant=True))
    assert table["PatientName"].to_pylist() == ["Doe"]
    assert table["issues"].to_pylist() == [[{"column": "PatientName", "reason": "odd_length"}]]
    with pytest.raises(ValueError, match="'ignore'"):
        arrow_dicom.read_attributes(paths, ["PatientName"], errors="ignore")
