//! Behaviour of the reader on files built by hand from the standard.
#![allow(clippy::restriction, clippy::pedantic, missing_docs)] // the strict lints are for library code

mod common;

use arrow_array::cast::AsArray;
use arrow_array::types::UInt64Type;
use arrow_dicom::{Error, ParseErrorKind, ReadOptions, element_schema, read_bytes};
use common::*;

#[derive(Debug, Clone, PartialEq)]
struct Row {
    offset: u64,
    path: String,
    vr: String,
    value: Option<Vec<u8>>,
    text: Option<String>,
    status: Option<String>,
    deviations: Vec<String>,
}

fn rows_with(data: &[u8], options: ReadOptions) -> Result<Vec<Row>, Error> {
    let mut rows = Vec::new();
    for batch in read_bytes("test", data, options)? {
        assert_eq!(batch.schema(), element_schema());
        let string = |name: &str, i: usize| {
            let array = batch.column_by_name(name).unwrap().as_string::<i32>();
            array.iter().nth(i).unwrap().map(str::to_owned)
        };
        let value = batch.column_by_name("value").unwrap().as_binary::<i64>();
        let text = batch.column_by_name("text").unwrap().as_string::<i64>();
        let offset = batch.column_by_name("offset").unwrap().as_primitive::<UInt64Type>();
        let deviations = batch.column_by_name("deviations").unwrap().as_list::<i32>();
        for i in 0..batch.num_rows() {
            rows.push(Row {
                offset: offset.value(i),
                path: string("path", i).unwrap(),
                vr: string("vr", i).unwrap(),
                value: value.iter().nth(i).unwrap().map(<[u8]>::to_vec),
                text: text.iter().nth(i).unwrap().map(str::to_owned),
                status: string("text_status", i),
                deviations: deviations.iter().nth(i).unwrap().map_or(vec![], |list| {
                    list.as_string::<i32>().iter().map(|s| s.unwrap().to_owned()).collect()
                }),
            });
        }
    }
    Ok(rows)
}

fn rows(data: &[u8]) -> Vec<Row> {
    rows_with(data, ReadOptions::default()).unwrap()
}

fn row(data: &[u8], path: &str) -> Row {
    rows(data).into_iter().find(|r| r.path == path).unwrap()
}

fn error(data: &[u8]) -> ParseErrorKind {
    match read_bytes("test", data, ReadOptions::default()) {
        Err(Error::Parse { source, .. }) => source.kind,
        other => panic!("expected a parse error, got {other:?}"),
    }
}

#[test]
fn reads_nested_explicit_file_in_order() {
    let data = file(EXPLICIT_LE, &rich_data_set());
    let paths: Vec<_> = rows(&data).into_iter().map(|r| r.path).collect();
    assert_eq!(
        paths,
        [
            "00020000",
            "00020010",
            "00080005",
            "00080060",
            "00081140",
            "00081140[0].00081155",
            "00081140[1].00081155",
            "00082218",
            "00082218[0].00080100",
            "00082218[0].00080104",
            "00090010",
            "00091001",
            "00100010",
            "00280010",
            "00280011",
            "7FE00010",
        ]
    );
    assert_eq!(row(&data, "00100010").text.as_deref(), Some("Müller^Jo"));
    // The character set of the main data set applies inside items too.
    assert_eq!(row(&data, "00082218[0].00080104").text.as_deref(), Some("Thörax"));
}

#[test]
fn offsets_point_at_the_element_in_the_file() {
    let data = file(EXPLICIT_LE, &rich_data_set());
    for row in rows(&data) {
        let at = row.offset as usize;
        let tag = [data[at + 1], data[at], data[at + 3], data[at + 2]];
        let hex: String = tag.iter().map(|b| format!("{b:02X}")).collect();
        assert!(row.path.ends_with(&hex), "{} is not at byte {at}", row.path);
    }
}

#[test]
fn nested_character_set_ends_with_its_item() {
    let latin = [explicit(0x0008_0005, "CS", b"ISO_IR 100"), explicit(0x0008_0104, "LO", b"\xFC ")]
        .concat();
    let data = [
        explicit(0x0008_0005, "CS", b"ISO_IR 192"),
        explicit(
            0x0008_2218,
            "SQ",
            &[item(&latin), item(&explicit(0x0008_0104, "LO", "ü".as_bytes()))].concat(),
        ),
        explicit(0x0010_0010, "PN", "ü".as_bytes()),
    ]
    .concat();
    let data = file(EXPLICIT_LE, &data);
    for path in ["00082218[0].00080104", "00082218[1].00080104", "00100010"] {
        assert_eq!(row(&data, path).text.as_deref(), Some("ü"), "{path}");
    }
}

#[test]
fn pixel_data_is_listed_but_only_copied_on_request() {
    let data = file(EXPLICIT_LE, &rich_data_set());
    assert_eq!(row(&data, "7FE00010").value, None);
    let all = rows_with(&data, ReadOptions::default().with_pixel_data(true)).unwrap();
    assert_eq!(all.last().unwrap().value.as_deref(), Some(&[1, 0, 2, 0, 3, 0, 4, 0][..]));
}

#[test]
fn reads_encapsulated_fragments() {
    let pixels = [
        explicit_header(0x7FE0_0010, "OB", UNDEFINED),
        item(b""),
        item(&[0xFF, 0xD8]),
        item(&[0xFF, 0xD9]),
        sequence_end(),
    ]
    .concat();
    let data = file(JPEG_BASELINE, &pixels);
    assert_eq!(rows(&data).last().unwrap().path, "7FE00010");
    let all = rows_with(&data, ReadOptions::default().with_pixel_data(true)).unwrap();
    let fragments: Vec<_> =
        all[3..].iter().map(|r| (r.path.as_str(), r.value.clone().unwrap())).collect();
    assert_eq!(
        fragments,
        [
            ("7FE00010[0]", vec![]),
            ("7FE00010[1]", vec![0xFF, 0xD8]),
            ("7FE00010[2]", vec![0xFF, 0xD9]),
        ]
    );
    // The same bytes in a native transfer syntax are a contradiction.
    assert!(matches!(error(&file(EXPLICIT_LE, &pixels)), ParseErrorKind::UndefinedLength(_)));
}

#[test]
fn implicit_vr_follows_pixel_representation() {
    let smallest = |sign: Option<u16>| {
        let mut data = Vec::new();
        if let Some(sign) = sign {
            data.extend(implicit(0x0028_0103, &sign.to_le_bytes()));
        }
        data.extend(implicit(0x0028_0106, &(-5i16).to_le_bytes()));
        row(&file(IMPLICIT_LE, &data), "00280106").vr
    };
    assert_eq!(smallest(Some(1)), "SS");
    assert_eq!(smallest(Some(0)), "US");
    assert_eq!(smallest(None), "US or SS");
}

#[test]
fn implicit_vr_does_not_guess_private_elements() {
    let data = [implicit(0x0009_0010, b"ACME"), implicit(0x0009_1001, b"\x01\x02")].concat();
    let data = file(IMPLICIT_LE, &data);
    assert_eq!(row(&data, "00090010").vr, "LO");
    assert_eq!(row(&data, "00091001").vr, "UN");
}

#[test]
fn big_endian_values_become_little_endian() {
    let data = [
        explicit_be(0x0010_0010, "PN", b"AB"),
        explicit_be(0x0028_0009, "AT", &[0x00, 0x18, 0x10, 0x63]),
        explicit_be(0x0028_0010, "US", &512u16.to_be_bytes()),
        explicit_be(0x0040_9225, "FD", &1.5f64.to_be_bytes()),
    ]
    .concat();
    let data = file(EXPLICIT_BE, &data);
    let value = |path| row(&data, path).value.unwrap();
    assert_eq!(value("00100010"), b"AB");
    assert_eq!(value("00280009"), [0x18, 0x00, 0x63, 0x10]);
    assert_eq!(value("00280010"), 512u16.to_le_bytes());
    assert_eq!(value("00409225"), 1.5f64.to_le_bytes());
}

#[test]
fn undefined_length_un_is_implicit_inside() {
    let data = [
        explicit_header(0x0009_1001, "UN", UNDEFINED),
        item(&implicit(0x0010_0020, b"ID")),
        sequence_end(),
        explicit(0x0010_0020, "LO", b"ID"),
    ]
    .concat();
    let data = file(EXPLICIT_LE, &data);
    assert_eq!(row(&data, "00091001[0].00100020").text.as_deref(), Some("ID"));
    assert_eq!(row(&data, "00100020").text.as_deref(), Some("ID"));
}

#[test]
fn undecodable_text_keeps_its_bytes() {
    let data = file(EXPLICIT_LE, &explicit(0x0010_0010, "PN", b"M\xFC"));
    let row = row(&data, "00100010");
    assert_eq!(row.value.as_deref(), Some(&b"M\xFC"[..]));
    assert_eq!((row.text, row.status.as_deref()), (None, Some("invalid_bytes")));
}

#[test]
fn rejects_malformed_structure() {
    use ParseErrorKind::*;
    let explicit_file = |data: &[u8]| error(&file(EXPLICIT_LE, data));

    assert_eq!(error(b"not dicom"), NotDicom);
    assert!(matches!(error(&file(DEFLATED_LE, b"")), UnsupportedTransferSyntax(_)));
    assert!(matches!(error(&file("1.2.3", b"")), UnsupportedTransferSyntax(_)));
    assert!(matches!(explicit_file(&explicit(0x0010_0010, "ZZ", b"")), UnknownVr(_)));
    assert!(matches!(explicit_file(&explicit(0x0010_0010, "PN", b"A")), InvalidLength { .. }));
    assert!(matches!(explicit_file(&explicit(0x0028_9001, "UL", b"AB")), InvalidLength { .. }));
    assert!(matches!(explicit_file(&item(b"")), UnexpectedTag(_)));

    let duplicated = explicit(0x0010_0010, "PN", b"AB").repeat(2);
    assert!(matches!(explicit_file(&duplicated), TagOrder(_)));

    // The item claims more bytes than the sequence around it holds.
    let overlong = [implicit_header(0xFFFE_E000, 100), vec![0; 100]].concat();
    let sequence = [explicit_header(0x0008_1140, "SQ", 8), overlong].concat();
    assert!(matches!(explicit_file(&sequence), Truncated { needed: 100, available: 0 }));

    let mut nested = Vec::new();
    for _ in 0..1000 {
        nested.extend(explicit_header(0x0008_1140, "SQ", UNDEFINED));
        nested.extend(implicit_header(0xFFFE_E000, UNDEFINED));
    }
    assert_eq!(explicit_file(&nested), TooDeep);
}

/// Cutting a file anywhere must be noticed, except exactly between two
/// top-level elements, where DICOM itself gives no way to tell.
#[test]
fn truncation_is_detected_at_every_byte() {
    let data = file(EXPLICIT_LE, &rich_data_set());
    let whole = rows(&data);
    let data_set_start = whole[2].offset;
    let boundaries: Vec<u64> = whole
        .iter()
        .filter(|r| !r.path.contains('.') && r.offset >= data_set_start)
        .map(|r| r.offset)
        .collect();

    for cut in 0..data.len() {
        match rows_with(&data[..cut], ReadOptions::default()) {
            Err(_) => assert!(!boundaries.contains(&(cut as u64)), "cut at {cut}"),
            Ok(part) => {
                assert!(boundaries.contains(&(cut as u64)), "undetected cut at {cut}");
                assert_eq!(part, whole[..part.len()]);
            }
        }
    }
}

fn tolerant(data: &[u8]) -> Result<Vec<Row>, Error> {
    rows_with(data, ReadOptions::default().with_pixel_data(true).with_tolerant(true))
}

/// Read a file that only tolerant mode accepts, and list its deviations.
fn accepted(data: &[u8]) -> (Vec<Row>, Vec<(String, String)>) {
    error(data);
    let rows = tolerant(data).unwrap();
    let deviations = rows
        .iter()
        .flat_map(|r| r.deviations.iter().map(|d| (r.path.clone(), d.clone())))
        .collect();
    (rows, deviations)
}

fn found(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|&(path, d)| (path.to_owned(), d.to_owned())).collect()
}

fn tolerant_error(data: &[u8]) -> ParseErrorKind {
    match tolerant(data) {
        Err(Error::Parse { source, .. }) => source.kind,
        other => panic!("expected a parse error, got {other:?}"),
    }
}

/// Meta group without its group length, for transfer syntax `uid`.
fn syntax(uid: &[u8]) -> Vec<u8> {
    explicit(0x0002_0010, "UI", uid)
}

fn with_marker(rest: &[&[u8]]) -> Vec<u8> {
    [&[0; 128][..], b"DICM", &rest.concat()].concat()
}

#[test]
fn tolerant_mode_changes_nothing_for_valid_files() {
    let data = file(EXPLICIT_LE, &rich_data_set());
    let strict = rows_with(&data, ReadOptions::default().with_pixel_data(true)).unwrap();
    assert!(strict.iter().all(|r| r.deviations.is_empty()));
    assert_eq!(tolerant(&data).unwrap(), strict);
}

#[test]
fn tolerant_mode_records_odd_lengths() {
    let nested = item(&explicit(0x0008_0104, "LO", b"odd"));
    let data = [
        explicit(0x0008_2218, "SQ", &nested),
        explicit(0x0010_0010, "PN", b"A^B"),
        explicit(0x0010_0020, "LO", b"ID"),
        explicit(0x7FE0_0010, "OW", b"\x01\x02\x03"),
    ]
    .concat();
    let (rows, deviations) = accepted(&file(EXPLICIT_LE, &data));
    assert_eq!(
        deviations,
        found(&[
            ("00082218", "odd_length"),
            ("00082218[0].00080104", "odd_length"),
            ("00100010", "odd_length"),
            ("7FE00010", "odd_length"),
        ])
    );
    assert_eq!(rows[4].text.as_deref(), Some("A^B"));
    assert_eq!(rows[5].text.as_deref(), Some("ID"));
    assert_eq!(rows[6].value.as_deref(), Some(&b"\x01\x02\x03"[..]));
}

#[test]
fn numbers_of_the_wrong_size_are_never_accepted() {
    for (vr, value) in [("US", &b"\x01"[..]), ("US", b"\x01\x02\x03"), ("UL", b"\x01\x02")] {
        let data = file(EXPLICIT_LE, &explicit(0x0028_0010, vr, value));
        assert!(matches!(tolerant_error(&data), ParseErrorKind::InvalidLength { .. }));
    }
    // Big endian words cannot be swapped if one of them is incomplete.
    let mut words = 0x7FE0_0010u32.to_be_bytes().to_vec();
    words.extend(b"OW\0\0\0\0\0\x03\x01\x02\x03");
    let kind = tolerant_error(&file(EXPLICIT_BE, &words));
    assert!(matches!(kind, ParseErrorKind::InvalidLength { .. }));
}

#[test]
fn odd_fragments_are_recorded_even_without_pixel_data() {
    let pixels = [
        explicit_header(0x7FE0_0010, "OB", UNDEFINED),
        item(b""),
        item(b"\x01\x02\x03"),
        sequence_end(),
    ]
    .concat();
    let data = file(JPEG_BASELINE, &pixels);
    let (rows, deviations) = accepted(&data);
    assert_eq!(deviations, found(&[("7FE00010[1]", "odd_length")]));
    assert_eq!(rows.last().unwrap().value.as_deref(), Some(&b"\x01\x02\x03"[..]));

    let rows = rows_with(&data, ReadOptions::default().with_tolerant(true)).unwrap();
    let last = rows.last().unwrap();
    assert_eq!((last.path.as_str(), &last.value), ("7FE00010[1]", &None));
    assert_eq!(last.deviations, ["odd_length"]);
}

#[test]
fn tolerant_mode_keeps_every_misplaced_element() {
    let id = |value: &[u8]| explicit(0x0010_0020, "LO", value);
    let data = [
        id(b"A1"),
        explicit(0x0008_0060, "CS", b"CT"),
        explicit(0x0010_0030, "DA", b""),
        id(b"B2"),
        // The same tag in another data set is not a duplicate.
        explicit(
            0x0010_1002,
            "SQ",
            &[item(&[id(b"C3"), explicit(0x0008_0060, "CS", b"MR")].concat()), item(&id(b"D4"))]
                .concat(),
        ),
    ]
    .concat();
    let (rows, deviations) = accepted(&file(EXPLICIT_LE, &data));
    assert_eq!(
        deviations,
        found(&[
            ("00080060", "tag_order"),
            ("00100020", "duplicate_tag"),
            ("00101002[0].00080060", "tag_order"),
        ])
    );
    let ids: Vec<_> = rows
        .iter()
        .filter(|r| r.path.ends_with("00100020"))
        .map(|r| r.text.as_deref().unwrap())
        .collect();
    assert_eq!(ids, ["A1", "B2", "C3", "D4"]);
}

/// Accepting these would leave it open how other elements are to be read.
#[test]
fn elements_that_control_others_must_be_unique_and_in_order() {
    let latin = explicit(0x0008_0005, "CS", b"ISO_IR 100");
    let utf8 = explicit(0x0008_0005, "CS", b"ISO_IR 192");
    let name = explicit(0x0010_0010, "PN", b"AB");
    let sign = explicit(0x0028_0103, "US", &[1, 0]);
    let smallest = explicit(0x0028_0106, "SS", &[1, 0]);
    for data in [
        [latin.clone(), utf8].concat(),
        [name.clone(), latin].concat(),
        [sign.clone(), sign.clone()].concat(),
        // In order compared to its neighbour, but too late all the same.
        [smallest, name, sign].concat(),
    ] {
        let kind = tolerant_error(&file(EXPLICIT_LE, &data));
        assert!(matches!(kind, ParseErrorKind::TagOrder(_)), "{kind:?}");
    }
    let uid = syntax(b"1.2.840.10008.1.2\0");
    let kind = tolerant_error(&with_marker(&[&uid, &uid]));
    assert!(matches!(kind, ParseErrorKind::TagOrder(_)), "{kind:?}");
}

#[test]
fn tolerant_mode_handles_damaged_headers() {
    let whole = file(EXPLICIT_LE, &rich_data_set());
    let body = rich_data_set();
    let uid = syntax(b"1.2.840.10008.1.2.1\0");
    let length = |n: u32| explicit(0x0002_0000, "UL", &n.to_le_bytes());
    let version = explicit(0x0002_0012, "UI", b"1.2\0");
    let first = |rows: &[Row]| rows[0].path.clone();

    let cases: [(Vec<u8>, &[&str]); 7] = [
        (whole[128 + 4..].to_vec(), &["missing_preamble"]),
        (with_marker(&[&uid, &body]), &["missing_meta_group_length"]),
        (with_marker(&[&length(4), &uid, &body]), &["wrong_meta_group_length"]),
        (with_marker(&[&length(200), &uid, &body]), &["wrong_meta_group_length"]),
        (with_marker(&[&length(12), &version, &body]), &["missing_transfer_syntax"]),
        (with_marker(&[&body]), &["missing_file_meta", "missing_transfer_syntax"]),
        (body.clone(), &["missing_preamble", "missing_file_meta", "missing_transfer_syntax"]),
    ];
    let content = |rows: &[Row]| -> Vec<_> {
        let main = rows.iter().filter(|r| !r.path.starts_with("0002"));
        main.map(|r| (r.path.clone(), r.vr.clone(), r.value.clone(), r.text.clone())).collect()
    };
    let expected = content(&tolerant(&whole).unwrap());
    for (data, names) in cases {
        let (rows, deviations) = accepted(&data);
        let path = first(&rows);
        let names: Vec<_> = names.iter().map(|n| (path.clone(), (*n).to_owned())).collect();
        assert_eq!(deviations, names);
        assert_eq!(content(&rows), expected);
    }

    // An unpadded transfer syntax UID is common.
    let (_, deviations) =
        accepted(&with_marker(&[&length(27), &syntax(b"1.2.840.10008.1.2.1"), &body]));
    assert_eq!(deviations, found(&[("00020010", "odd_length")]));
}

#[test]
fn bare_data_sets_are_read_in_the_one_encoding_that_fits() {
    let number = |rows: &[Row]| rows.last().unwrap().value.clone().unwrap();
    let little = [implicit(0x0008_0060, b"CT"), implicit(0x0028_0010, &[0, 2])].concat();
    let (rows, _) = accepted(&little);
    assert_eq!((rows[0].text.as_deref(), number(&rows)), (Some("CT"), vec![0, 2]));

    let big =
        [explicit_be(0x0008_0060, "CS", b"CT"), explicit_be(0x0028_0010, "US", &[2, 0])].concat();
    let (rows, _) = accepted(&big);
    assert_eq!((rows[0].text.as_deref(), number(&rows)), (Some("CT"), vec![0, 2]));

    // Two elements in explicit VR, but also a single long one in implicit VR.
    let long = u32::from(u16::from_le_bytes(*b"DA"));
    let ambiguous = [
        explicit(0x0008_0020, "DA", b""),
        explicit_header(0x7FE0_0010, "OB", long - 12),
        vec![0; long as usize - 12],
    ]
    .concat();
    assert_eq!(tolerant_error(&ambiguous), ParseErrorKind::UndeterminedEncoding);
    // Stating the encoding settles it.
    assert_eq!(tolerant(&file(EXPLICIT_LE, &ambiguous)).unwrap().len(), 4);
    assert_eq!(tolerant(&file(IMPLICIT_LE, &ambiguous)).unwrap().len(), 3);

    // Compressed with an unknown codec, damaged, or not DICOM at all.
    let compressed = [
        explicit(0x0008_0060, "CS", b"CT"),
        explicit_header(0x7FE0_0010, "OB", UNDEFINED),
        item(b""),
        sequence_end(),
    ]
    .concat();
    assert_eq!(tolerant_error(&compressed), ParseErrorKind::UndeterminedEncoding);
    assert_eq!(tolerant_error(&little[..little.len() - 1]), ParseErrorKind::UndeterminedEncoding);
    assert_eq!(tolerant_error(b"\x08\0 not dicom"), ParseErrorKind::UndeterminedEncoding);
    assert_eq!(tolerant_error(b"not dicom"), ParseErrorKind::NotDicom);
}

/// Some writers declare an odd length but pad the value anyway. Taking the
/// length at its word then leads to the wrong place, which must be noticed.
#[test]
fn odd_length_with_undeclared_padding_is_refused() {
    let tags = [0x0008_0060, 0x0008_0070, 0x0010_0010, 0x0010_0020, 0x0020_0010];
    for at in 0..tags.len() {
        for (uid, implicit_vr) in [(EXPLICIT_LE, false), (IMPLICIT_LE, true)] {
            let mut data = Vec::new();
            for (i, &tag) in tags.iter().enumerate() {
                let value: &[u8] = if i == at { b"ABC" } else { b"ABCD" };
                data.extend(if implicit_vr {
                    implicit(tag, value)
                } else {
                    explicit(tag, "LO", value)
                });
                if i == at {
                    data.push(b' ');
                }
            }
            // Room for a misread length to stay within the file.
            let pixels = vec![0x20; 200_000];
            data.extend(if implicit_vr {
                implicit(0x7FE0_0010, &pixels)
            } else {
                explicit(0x7FE0_0010, "OW", &pixels)
            });
            let result = tolerant(&file(uid, &data));
            assert!(result.is_err(), "padding after element {at}, implicit {implicit_vr}");
        }
    }
}

/// In implicit VR an unknown tag in the wrong place cannot be told from noise.
#[test]
fn implicit_vr_needs_misplaced_tags_to_be_known() {
    let read = |tag| {
        let data = [implicit(0x0010_0010, b"AB"), implicit(tag, b"CD")].concat();
        tolerant(&file(IMPLICIT_LE, &data))
    };
    assert_eq!(read(0x0008_0060).unwrap().last().unwrap().deviations, ["tag_order"]);
    for tag in [0x0008_FFF1, 0x0009_1001, 0x0008_0000] {
        assert!(read(tag).is_err(), "{tag:08X}");
    }
}

#[test]
fn tolerant_mode_still_detects_truncation() {
    let data = file(EXPLICIT_LE, &rich_data_set());
    for cut in 1..data.len() {
        let strict = rows_with(&data[..cut], ReadOptions::default().with_pixel_data(true));
        assert_eq!(strict.is_ok(), tolerant(&data[..cut]).is_ok(), "cut at {cut}");
    }

    // Cut between two meta elements, so that all of the data set is missing.
    let length = explicit(0x0002_0000, "UL", &40u32.to_le_bytes());
    let data = with_marker(&[&length, &syntax(b"1.2.840.10008.1.2.1\0")]);
    assert!(matches!(tolerant_error(&data), ParseErrorKind::Truncated { needed: 40, .. }));
}
