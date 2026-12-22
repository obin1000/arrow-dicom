"""The Python interface, and its hand-over to Arrow consumers."""

import arrow_dicom
import polars as pl
import pyarrow as pa
import pytest


def test_pyarrow(make_file):
    table = pa.table(arrow_dicom.read(make_file("a.dcm")))
    table.validate(full=True)
    assert table["tag"].to_pylist() == [0x00020000, 0x00020010, 0x00100010]
    assert table["text"].to_pylist()[-1] == "Doe^Jane"


def test_polars_reads_several_files(make_file):
    paths = [make_file("a.dcm", b"A^A "), make_file("b.dcm", b"B^B ")]
    frame = pl.DataFrame(arrow_dicom.read(paths))
    names = frame.filter(pl.col("keyword") == "PatientName")["text"].to_list()
    assert names == ["A^A", "B^B"]


def test_deviations_are_refused_or_recorded(make_file):
    path = make_file("odd.dcm", b"Doe")
    with pytest.raises(Exception, match="invalid length 3"):
        pa.table(arrow_dicom.read(path))
    frame = pl.DataFrame(arrow_dicom.read(path, tolerant=True))
    odd = frame.filter(pl.col("deviations").is_not_null())
    assert odd.select("keyword", "text", "deviations").rows() == [
        ("PatientName", "Doe", ["odd_length"])
    ]


def test_schema_is_known_without_reading():
    schema = pa.schema(arrow_dicom.read("does-not-exist.dcm"))
    assert schema.field("value").type == pa.large_binary()


def test_unreadable_file_is_reported_by_name(make_file, tmp_path):
    broken = tmp_path / "broken.dcm"
    broken.write_bytes(make_file("a.dcm").read_bytes()[:-1])
    with pytest.raises(Exception, match=r"broken\.dcm.*truncated"):
        pa.table(arrow_dicom.read([make_file("a.dcm"), broken]))


def test_stream_can_only_be_consumed_once(make_file):
    stream = arrow_dicom.read(make_file("a.dcm"))
    pa.table(stream)
    with pytest.raises(ValueError, match="already been consumed"):
        pa.table(stream)
