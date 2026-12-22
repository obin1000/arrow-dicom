"""Run the Python examples in the documentation, each on its own."""

import re
import struct
from pathlib import Path

import pytest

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

    names = {}
    exec(code, names)  # noqa: S102, our own documentation
    output = capsys.readouterr().out
    if "PatientName" in code:
        assert "Doe^Jane" in output
    if 'unpack("<H"' in code:
        assert output == "512\n"
    if "deviations" in code:
        assert "odd_length" in output
    if "except" in code:
        assert "odd.dcm" in output and "invalid length 3" in output
    if "wide" in code:
        assert names["wide"]["PatientID"].to_list() == ["P1", "P1"]
