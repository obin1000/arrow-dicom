"""Check the generated table of value multiplicities."""

import re
import sys
from pathlib import Path

from pydicom._dicom_dict import DicomDictionary

ROOT = Path(__file__).parents[3]
sys.path.insert(0, str(ROOT / "scripts"))

import generate_multiplicity  # noqa: E402

SOURCE = generate_multiplicity.dictionary_source()


def test_generated_file_is_up_to_date():
    assert generate_multiplicity.TARGET.read_text("utf-8") == generate_multiplicity.generate()


def test_same_multiplicity_as_pydicom():
    ours = generate_multiplicity.multiplicities(SOURCE)
    compared = 0
    for tag, (vr, vm, *_) in DicomDictionary.items():
        if vr == "SQ" or tag not in ours:
            continue
        low, high, step = ours[tag]
        numbers = [int(n) for n in re.findall(r"\d+", vm.removesuffix(" or 1"))]
        assert low == numbers[0], (hex(tag), vm)
        if vm.endswith("n") or "n or" in vm:
            assert (high, step) == (0, numbers[1] if len(numbers) > 1 else 1), (hex(tag), vm)
        else:
            assert (high, step) == (numbers[-1], 1), (hex(tag), vm)
        compared += 1
    assert compared >= 3805
