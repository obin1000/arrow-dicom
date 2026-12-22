//! Builds DICOM files byte by byte, independently of the reader under test.
#![allow(dead_code)]

pub const IMPLICIT_LE: &str = "1.2.840.10008.1.2";
pub const EXPLICIT_LE: &str = "1.2.840.10008.1.2.1";
pub const EXPLICIT_BE: &str = "1.2.840.10008.1.2.2";
pub const DEFLATED_LE: &str = "1.2.840.10008.1.2.1.99";
pub const JPEG_BASELINE: &str = "1.2.840.10008.1.2.4.50";

pub const UNDEFINED: u32 = 0xFFFF_FFFF;

/// Preamble, `DICM` and file meta group, followed by `data_set`.
pub fn file(transfer_syntax: &str, data_set: &[u8]) -> Vec<u8> {
    let mut uid = transfer_syntax.as_bytes().to_vec();
    if uid.len() % 2 == 1 {
        uid.push(0);
    }
    let rest = explicit(0x0002_0010, "UI", &uid);
    let mut out = vec![0; 128];
    out.extend(b"DICM");
    out.extend(explicit(0x0002_0000, "UL", &(rest.len() as u32).to_le_bytes()));
    out.extend(rest);
    out.extend(data_set);
    out
}

fn tag_le(tag: u32) -> Vec<u8> {
    let mut out = ((tag >> 16) as u16).to_le_bytes().to_vec();
    out.extend((tag as u16).to_le_bytes());
    out
}

fn is_long(vr: &str) -> bool {
    ["OB", "OD", "OF", "OL", "OV", "OW", "SQ", "SV", "UC", "UN", "UR", "UT", "UV"].contains(&vr)
}

/// Explicit VR little endian header with an arbitrary declared length.
pub fn explicit_header(tag: u32, vr: &str, length: u32) -> Vec<u8> {
    let mut out = tag_le(tag);
    out.extend(vr.as_bytes());
    if is_long(vr) {
        out.extend([0, 0]);
        out.extend(length.to_le_bytes());
    } else {
        out.extend(u16::try_from(length).unwrap().to_le_bytes());
    }
    out
}

pub fn explicit(tag: u32, vr: &str, value: &[u8]) -> Vec<u8> {
    let mut out = explicit_header(tag, vr, value.len() as u32);
    out.extend(value);
    out
}

pub fn implicit_header(tag: u32, length: u32) -> Vec<u8> {
    let mut out = tag_le(tag);
    out.extend(length.to_le_bytes());
    out
}

pub fn implicit(tag: u32, value: &[u8]) -> Vec<u8> {
    let mut out = implicit_header(tag, value.len() as u32);
    out.extend(value);
    out
}

/// Explicit VR big endian element with a 16-bit length. `value` is already big endian.
pub fn explicit_be(tag: u32, vr: &str, value: &[u8]) -> Vec<u8> {
    assert!(!is_long(vr));
    let mut out = tag.to_be_bytes().to_vec();
    out.extend(vr.as_bytes());
    out.extend((value.len() as u16).to_be_bytes());
    out.extend(value);
    out
}

pub fn item(value: &[u8]) -> Vec<u8> {
    implicit(0xFFFE_E000, value)
}

pub fn undefined_item(value: &[u8]) -> Vec<u8> {
    [implicit_header(0xFFFE_E000, UNDEFINED), value.to_vec(), implicit(0xFFFE_E00D, b"")].concat()
}

pub fn sequence_end() -> Vec<u8> {
    implicit(0xFFFE_E0DD, b"")
}

/// A data set touching most features: charsets, nesting, private tags, pixels.
pub fn rich_data_set() -> Vec<u8> {
    let nested =
        [explicit(0x0008_0100, "SH", b"T-1 "), explicit(0x0008_0104, "LO", "Thörax ".as_bytes())]
            .concat();
    [
        explicit(0x0008_0005, "CS", b"ISO_IR 192"),
        explicit(0x0008_0060, "CS", b"CT"),
        explicit_header(0x0008_1140, "SQ", UNDEFINED),
        undefined_item(&explicit(0x0008_1155, "UI", b"1.2.3\0")),
        item(&explicit(0x0008_1155, "UI", b"1.2.4\0")),
        sequence_end(),
        explicit(0x0008_2218, "SQ", &item(&nested)),
        explicit(0x0009_0010, "LO", b"ACME"),
        explicit(0x0009_1001, "UN", b"\x01\x02"),
        explicit(0x0010_0010, "PN", "Müller^Jo".as_bytes()),
        explicit(0x0028_0010, "US", &2u16.to_le_bytes()),
        explicit(0x0028_0011, "US", &2u16.to_le_bytes()),
        explicit(0x7FE0_0010, "OW", &[1, 0, 2, 0, 3, 0, 4, 0]),
    ]
    .concat()
}
