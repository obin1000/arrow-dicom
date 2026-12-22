"""Run the Python examples in the documentation, each on its own."""

import re
import struct
from pathlib import Path

import arrow_dicom
import pyarrow as pa
import pydicom
import pytest
from conftest import explicit

ROOT = Path(__file__).parents[3]
EXAMPLES = [
    pytest.param(code, id=f"{name}-{i}")
    for name in ["README.md", "llms.txt"]
    for i, code in enumerate(
        re.findall(r"^```python\n(.*?)^```", (ROOT / name).read_text("utf-8"), re.M | re.S)
    )
]


def test_examples_were_found():
    assert len(EXAMPLES) >= 8


@pytest.mark.parametrize("code", EXAMPLES)
def test_example_runs(code, make_file, tmp_path, monkeypatch, capsys):
    patient_id = struct.pack("<HH2sH2s", 0x0010, 0x0020, b"LO", 2, b"P1")
    rows = struct.pack("<HH2sHH", 0x0028, 0x0010, b"US", 2, 512)
    for name in ["a.dcm", "b.dcm"]:
        path = make_file(name)
        path.write_bytes(path.read_bytes() + patient_id + rows)
    make_file("odd.dcm", b"Doe")
    monkeypatch.chdir(tmp_path)

    exec(code, {})  # noqa: S102, our own documentation
    output = capsys.readouterr().out
    if "PatientName" in code:
        assert "Doe^Jane" in output
    if '"Rows"' in code and "duckdb" not in code:
        assert "512" in output
    if "duckdb" in code:
        assert "P1" in output and "2" in output
    if "deviations" in code:
        assert "odd_length" in output
    if "except" in code:
        assert "odd.dcm" in output and "invalid length 3" in output
    if "report" in code:
        assert "odd.dcm" in output
        # The README shows only the refused files.
        assert ("a.dcm" in output) == ("PatientName" in code)


def as_markdown(rows: list[dict]) -> str:
    """Show rows the way the README does."""

    def cell(name, value):
        if value is None:
            return "*null*"
        if name == "tag":
            return f"`0x{value:08X}`"
        if name == "value":
            return f"`{value.hex(' ').upper()}`"
        return f"`{value}`" if name == "path" else str(value)

    names = list(rows[0])
    lines = [names, ["---"] * len(names)]
    lines += [[cell(n, row[n]) for n in names] for row in rows]
    return "\n".join(f"| {' | '.join(line)} |" for line in lines)


def test_input_and_output_example(make_file):
    item = explicit(0x00081155, b"UI", b"1.2.3\0")
    item = struct.pack("<HHI", 0xFFFE, 0xE000, len(item)) + item
    path = make_file("example.dcm", b"Doe^Zo\xeb ")
    whole = path.read_bytes()
    name = explicit(0x00100010, b"PN", b"Doe^Zo\xeb ")
    path.write_bytes(
        whole.removesuffix(name)
        + explicit(0x00080005, b"CS", b"ISO_IR 100")
        + explicit(0x00080060, b"CS", b"CT")
        + struct.pack("<HH2sHI", 0x0008, 0x1140, b"SQ", 0, len(item))
        + item
        + name
        + explicit(0x00280010, b"US", struct.pack("<H", 512))
    )
    rows = pa.table(arrow_dicom.read_elements(path)).to_pylist()
    assert all(row["deviations"] is None for row in rows)
    left_out = {"file", "deviations"}
    output = as_markdown(
        [{n: v for n, v in r.items() if n not in left_out} for r in rows if r["tag"] >> 16 != 2]
    )
    dump = "\n".join(line.rstrip() for line in str(pydicom.dcmread(path)).splitlines())
    dump = dump[dump.index("(0008,0005)") :]

    readme = (ROOT / "README.md").read_text("utf-8")
    assert f"```text\n{dump}\n```" in readme, dump
    assert f"\n{output}\n" in readme, output

    columns = ["PatientName", "Modality", "Rows", "StudyDate"]
    [row] = pa.table(arrow_dicom.read_attributes(path, columns)).to_pylist()
    output = as_markdown([row | {"file": path.name}])
    assert f"\n{output}\n" in readme, output
