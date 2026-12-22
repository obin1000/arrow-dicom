import struct

import pytest


def explicit(tag: int, vr: bytes, value: bytes) -> bytes:
    return struct.pack("<HH2sH", tag >> 16, tag & 0xFFFF, vr, len(value)) + value


@pytest.fixture
def make_file(tmp_path):
    """Write a small explicit VR little endian file and return its path."""

    def make(name: str, patient: bytes = b"Doe^Jane"):
        meta = explicit(0x00020010, b"UI", b"1.2.840.10008.1.2.1\0")
        length = explicit(0x00020000, b"UL", struct.pack("<I", len(meta)))
        path = tmp_path / name
        path.write_bytes(
            b"\0" * 128 + b"DICM" + length + meta + explicit(0x00100010, b"PN", patient)
        )
        return path

    return make
