"""Write a minimal DICOM file with three elements: two meta, and Patient's Name.

The second path gets the same file with an odd length name, which the standard
does not allow.
"""

import struct
import sys

uid = b"1.2.840.10008.1.2.1\0"
syntax = struct.pack("<HH2sH", 0x0002, 0x0010, b"UI", len(uid)) + uid
length = struct.pack("<HH2sHI", 0x0002, 0x0000, b"UL", 4, len(syntax))

for path, name in zip(sys.argv[1:], [b"A^B ", b"A^B"], strict=True):
    element = struct.pack("<HH2sH", 0x0010, 0x0010, b"PN", len(name)) + name
    with open(path, "wb") as f:
        f.write(b"\0" * 128 + b"DICM" + length + syntax + element)
