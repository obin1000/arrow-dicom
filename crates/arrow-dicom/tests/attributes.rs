//! One row per file: which element ends up in which column, and what is reported.
#![allow(clippy::restriction, clippy::pedantic, missing_docs)] // the strict lints are for library code

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use arrow_array::cast::AsArray;
use arrow_array::types::{Date32Type, Float64Type, UInt16Type};
use arrow_array::{Array, RecordBatch, RecordBatchReader};
use arrow_dicom::{AttributeOptions, AttributeReader, Column, ColumnErrorReason};
use arrow_schema::DataType;
use common::*;

/// A directory with files, removed at the end of the test.
struct Files(PathBuf, Vec<PathBuf>);

impl Files {
    fn new(contents: &[Vec<u8>]) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("arrow-dicom-attributes-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = contents.iter().enumerate().map(|(i, data)| {
            let path = dir.join(format!("{i}.dcm"));
            std::fs::write(&path, data).unwrap();
            path
        });
        let paths = paths.collect();
        Self(dir, paths)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn columns(requests: &[&str]) -> Vec<Column> {
    requests.iter().map(|r| Column::new(r).unwrap()).collect()
}

const TOLERANT: fn() -> AttributeOptions = || AttributeOptions::default().with_tolerant(true);

/// Read files into a single batch.
fn read_with(contents: &[Vec<u8>], requests: &[&str], options: AttributeOptions) -> RecordBatch {
    let files = Files::new(contents);
    let mut reader = AttributeReader::new(files.1.clone(), columns(requests), options).unwrap();
    let batch = reader.next().unwrap().unwrap();
    assert_eq!(batch.schema(), reader.schema());
    assert!(reader.next().is_none());
    batch
}

fn read(contents: &[Vec<u8>], requests: &[&str]) -> RecordBatch {
    read_with(contents, requests, AttributeOptions::default())
}

fn texts(batch: &RecordBatch, name: &str) -> Vec<Option<String>> {
    let array = batch.column_by_name(name).unwrap();
    array.as_string::<i64>().iter().map(|t| t.map(str::to_owned)).collect()
}

fn some(texts: &[&str]) -> Vec<Option<String>> {
    texts.iter().map(|t| Some(t.to_string())).collect()
}

/// The issues of one row, as "column: reason".
fn issues(batch: &RecordBatch, row: usize) -> Vec<String> {
    let lists = batch.column_by_name("issues").unwrap().as_list::<i32>();
    if lists.is_null(row) {
        return vec![];
    }
    let list = lists.value(row);
    let list = list.as_struct();
    let (column, reason) = (list.column(0).as_string::<i32>(), list.column(1).as_string::<i32>());
    column
        .iter()
        .zip(reason)
        .map(|(c, r)| format!("{}: {}", c.unwrap_or("file"), r.unwrap()))
        .collect()
}

fn reason(request: &str) -> ColumnErrorReason {
    Column::new(request).unwrap_err().reason
}

const SERIES: &str =
    "ReferencedSeriesSequence[1].ReferencedInstanceSequence[0].ReferencedSOPInstanceUID";

#[test]
fn gives_one_typed_row_per_file() {
    let first = file(
        EXPLICIT_LE,
        &[
            explicit(0x0008_0020, "DA", b"19700102"),
            explicit(0x0010_0020, "LO", b"P1"),
            explicit(0x0028_0010, "US", &512u16.to_le_bytes()),
            explicit(0x0028_0030, "DS", b"0.5\\0.25"),
        ]
        .concat(),
    );
    let second = file(IMPLICIT_LE, &implicit(0x0010_0020, b"P2"));
    let requests = ["PatientID", "StudyDate", "00280010", "PixelSpacing"];
    let batch = read(&[first, second], &requests);

    let schema = batch.schema();
    let names: Vec<_> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    assert_eq!(
        names,
        ["file", "PatientID", "StudyDate", "00280010", "PixelSpacing", "issues", "error"]
    );
    assert_eq!(batch.num_rows(), 2);
    assert_eq!(texts(&batch, "PatientID"), some(&["P1", "P2"]));
    let days = batch.column(2).as_primitive::<Date32Type>();
    assert_eq!(days.iter().collect::<Vec<_>>(), [Some(1), None]);
    let rows = batch.column(3).as_primitive::<UInt16Type>();
    assert_eq!(rows.iter().collect::<Vec<_>>(), [Some(512), None]);
    let spacing = batch.column(4).as_list::<i32>();
    assert_eq!(spacing.value(0).as_primitive::<Float64Type>().values(), &[0.5, 0.25]);
    assert!(spacing.is_null(1));
    // Absent is a null without a reason.
    assert_eq!(batch.column_by_name("issues").unwrap().null_count(), 2);
    assert_eq!(batch.column_by_name("error").unwrap().null_count(), 2);
}

#[test]
fn the_schema_does_not_depend_on_the_files() {
    let requests = ["Rows", "ImageType", "SmallestImagePixelValue", "PatientID"];
    let reader = AttributeReader::new([], columns(&requests), AttributeOptions::default()).unwrap();
    let schema = reader.schema();
    assert_eq!(reader.count(), 0);
    let types: Vec<_> =
        schema.fields().iter().skip(1).take(4).map(|f| f.data_type().clone()).collect();
    assert_eq!(types[0], DataType::UInt16);
    assert!(matches!(&types[1], DataType::List(f) if f.data_type() == &DataType::LargeUtf8));
    assert_eq!(types[2..], [DataType::Int32, DataType::LargeUtf8]);
    assert_eq!(read(&[file(EXPLICIT_LE, &rich_data_set())], &requests).schema(), schema);
}

#[test]
fn requests_are_checked_before_files_are_opened() {
    use ColumnErrorReason::*;
    for (request, expected) in [
        ("PatientId", Unknown),
        ("", Unknown),
        ("0010002", Unknown),
        ("00091001", Unknown),
        ("OverlayRows", Repeating),
        ("60000010", Repeating),
        ("ReferencedImageSequence", IsSequence),
        ("ReferencedImageSequence[0]", IsSequence),
        ("ReferencedImageSequence.ReferencedSOPInstanceUID", MissingItem),
        ("ReferencedImageSequence[].ReferencedSOPInstanceUID", MissingItem),
        ("ReferencedImageSequence[-1].ReferencedSOPInstanceUID", MissingItem),
        ("ReferencedImageSequence[+1].ReferencedSOPInstanceUID", MissingItem),
        ("ReferencedImageSequence[99999999999].ReferencedSOPInstanceUID", MissingItem),
        ("PatientID[0]", NotASequence),
        ("PatientID[0].Rows", NotASequence),
        ("PixelData", PixelData),
        ("7FE00008", PixelData),
    ] {
        assert_eq!(reason(request), expected, "{request}");
    }

    for names in [["PatientID", "PatientID"], ["PatientID", "file"], ["issues", "PatientID"]] {
        let columns = names.map(|n| Column::new("PatientID").unwrap().named(n)).to_vec();
        let error = AttributeReader::new([], columns, AttributeOptions::default()).unwrap_err();
        assert_eq!(error.reason, DuplicateName, "{names:?}");
    }
    // The same attribute twice is fine under two names.
    let twice =
        vec![Column::new("PatientID").unwrap(), Column::new("PatientID").unwrap().named("id")];
    assert!(AttributeReader::new([], twice, AttributeOptions::default()).is_ok());
}

/// Two series with two instances each. All of these UIDs differ.
fn nested(undefined: bool) -> Vec<u8> {
    let sequence = |tag, items: Vec<Vec<u8>>| {
        if undefined {
            let items: Vec<_> = items.iter().map(|i| undefined_item(i)).collect();
            [explicit_header(tag, "SQ", UNDEFINED), items.concat(), sequence_end()].concat()
        } else {
            explicit(tag, "SQ", &items.iter().map(|i| item(i)).collect::<Vec<_>>().concat())
        }
    };
    let instance = |uid: &[u8]| explicit(0x0008_1155, "UI", uid);
    let series = |a: &[u8], b: &[u8]| sequence(0x0008_1199, vec![instance(a), instance(b)]);
    let referenced = |a, b| sequence(0x0008_114A, vec![series(a, b)]);
    file(
        EXPLICIT_LE,
        &[
            sequence(0x0008_1115, vec![referenced(b"1.10", b"1.11"), referenced(b"1.20", b"1.21")]),
            sequence(0x0008_1140, vec![instance(b"1.30"), instance(b"1.31")]),
            // The same attribute at the same position, in another sequence.
            sequence(0x0008_2112, vec![instance(b"1.40"), instance(b"1.41")]),
        ]
        .concat(),
    )
}

#[test]
fn only_the_exact_place_in_nested_sequences_counts() {
    for undefined in [false, true] {
        let deep = "ReferencedSeriesSequence[1].ReferencedInstanceSequence[0].\
                    ReferencedSOPSequence[1].ReferencedSOPInstanceUID";
        let requests = [
            deep,
            "ReferencedImageSequence[0].ReferencedSOPInstanceUID",
            "00081140[1].00081155",
            "ReferencedImageSequence[2].ReferencedSOPInstanceUID",
            "ReferencedSOPInstanceUID",
            SERIES,
        ];
        let batch = read(&[nested(undefined)], &requests);
        let found: Vec<_> = requests.iter().map(|r| texts(&batch, r)[0].clone()).collect();
        let expected = [Some("1.21"), Some("1.30"), Some("1.31"), None, None, None];
        assert_eq!(found, expected.map(|t| t.map(str::to_owned)), "undefined: {undefined}");
        assert_eq!(issues(&batch, 0), [""; 0]);
    }
}

#[test]
fn nested_text_uses_the_character_set_of_its_item() {
    let meaning = |charset: Option<&[u8]>, text: &[u8]| {
        let charset = charset.map(|c| explicit(0x0008_0005, "CS", c)).unwrap_or_default();
        item(&[charset, explicit(0x0008_0104, "LO", text)].concat())
    };
    let items = [
        meaning(Some(b"ISO_IR 192"), "Hüfte".as_bytes()),
        // Without its own, the one of the file applies, not that of the item before.
        meaning(None, b"H\xFCfte "),
        meaning(Some(b"GB18030 "), b"\xB9\xC7"),
    ];
    let data = [
        explicit(0x0008_0005, "CS", b"ISO_IR 100"),
        explicit(0x0008_2218, "SQ", &items.concat()),
        explicit(0x0010_0010, "PN", b"M\xFCller"),
    ];
    let requests = [
        "AnatomicRegionSequence[0].CodeMeaning",
        "AnatomicRegionSequence[1].CodeMeaning",
        "AnatomicRegionSequence[2].CodeMeaning",
        "PatientName",
    ];
    let batch = read(&[file(EXPLICIT_LE, &data.concat())], &requests);
    assert_eq!(texts(&batch, requests[0]), some(&["Hüfte"]));
    assert_eq!(texts(&batch, requests[1]), some(&["Hüfte"]));
    assert_eq!(texts(&batch, requests[2]), [None]);
    assert_eq!(texts(&batch, requests[3]), some(&["Müller"]));
    assert_eq!(issues(&batch, 0), [format!("{}: unsupported_charset", requests[2])]);
}

#[test]
fn a_value_that_does_not_fit_is_null_with_a_reason() {
    let data = [
        explicit(0x0008_0020, "DA", b"20231301"),
        explicit(0x0008_0030, "TM", b"1404"),
        explicit(0x0008_1140, "UN", b"\x01\x02"),
        explicit(0x0010_0020, "LO", b"P1"),
        explicit(0x0028_0030, "DS", b"0.5 "),
    ];
    let requests = [
        "StudyDate",
        "StudyTime",
        "ReferencedImageSequence[0].ReferencedSOPInstanceUID",
        "PatientID",
        "PixelSpacing",
    ];
    let good = file(EXPLICIT_LE, &explicit(0x0010_0020, "LO", b"P2"));
    let batch = read(&[file(EXPLICIT_LE, &data.concat()), good], &requests);
    assert_eq!(
        issues(&batch, 0),
        [
            "StudyDate: invalid_value",
            "StudyTime: partial_value",
            "ReferencedImageSequence[0].ReferencedSOPInstanceUID: unexpected_vr",
            "PixelSpacing: wrong_multiplicity",
        ]
    );
    for index in [1, 2, 3, 5] {
        assert_eq!(batch.column(index).null_count(), 2, "{index}");
    }
    assert_eq!(texts(&batch, "PatientID"), some(&["P1", "P2"]));
    assert_eq!(issues(&batch, 1), [""; 0]);
}

#[test]
fn duplicates_have_no_value_and_other_deviations_keep_it() {
    let data = [
        explicit(0x0010_0020, "LO", b"P1"),
        explicit(0x0010_0020, "LO", b"P2"),
        explicit(0x0010_0030, "DA", b"19700102"),
        explicit(0x0010_0010, "PN", b"Doe"),
        explicit(0x0010_4000, "LT", b"Other"),
    ];
    let requests = ["PatientID", "PatientName", "PatientBirthDate"];
    let batch = read_with(&[file(EXPLICIT_LE, &data.concat())], &requests, TOLERANT());
    assert_eq!(texts(&batch, "PatientID"), [None]);
    assert_eq!(texts(&batch, "PatientName"), some(&["Doe"]));
    // Patient Comments is odd too, but nobody asked for it.
    assert_eq!(
        issues(&batch, 0),
        ["PatientID: duplicate_tag", "PatientName: tag_order", "PatientName: odd_length"]
    );
}

#[test]
fn a_duplicate_sequence_makes_what_is_inside_uncertain() {
    let sequence = |uid| explicit(0x0008_1140, "SQ", &item(&explicit(0x0008_1155, "UI", uid)));
    let request = "ReferencedImageSequence[0].ReferencedSOPInstanceUID";
    // The second one is empty in the last case, and has nothing to overwrite with.
    for second in [sequence(b"1.31"), sequence(b"1.30"), explicit(0x0008_1140, "SQ", b"")] {
        let data = [sequence(b"1.30"), second].concat();
        let batch = read_with(&[file(EXPLICIT_LE, &data)], &[request], TOLERANT());
        assert_eq!(texts(&batch, request), [None]);
        assert_eq!(issues(&batch, 0), [format!("{request}: duplicate_tag")]);
    }
}

#[test]
fn deviations_of_the_whole_file_have_no_column() {
    let bare = [explicit(0x0008_0060, "CS", b"CT"), explicit(0x0010_0020, "LO", b"P1")].concat();
    let batch = read_with(&[bare], &["PatientID"], TOLERANT());
    assert_eq!(texts(&batch, "PatientID"), some(&["P1"]));
    assert_eq!(
        issues(&batch, 0),
        ["file: missing_preamble", "file: missing_file_meta", "file: missing_transfer_syntax"]
    );
}

fn patient(id: &[u8]) -> Vec<u8> {
    file(EXPLICIT_LE, &explicit(0x0010_0020, "LO", id))
}

/// Damaged only after the requested attribute.
fn truncated() -> Vec<u8> {
    let data = [explicit(0x0010_0020, "LO", b"P2"), explicit(0x0010_4000, "LT", b"Comments")];
    let mut data = file(EXPLICIT_LE, &data.concat());
    data.truncate(data.len() - 2);
    data
}

#[test]
fn a_bad_file_ends_the_stream_after_the_rows_before_it() {
    let files = Files::new(&[patient(b"P1"), truncated(), patient(b"P3")]);
    let mut reader =
        AttributeReader::new(files.1.clone(), columns(&["PatientID"]), AttributeOptions::default())
            .unwrap();
    assert_eq!(texts(&reader.next().unwrap().unwrap(), "PatientID"), some(&["P1"]));
    let message = reader.next().unwrap().unwrap_err().to_string();
    assert!(message.contains("1.dcm") && message.contains("truncated"), "{message}");
    assert!(reader.next().is_none());
}

#[test]
fn reported_errors_get_a_row_and_reading_goes_on() {
    let mut files = Files::new(&[patient(b"P1"), truncated(), patient(b"P3")]);
    files.1.push(files.0.join("missing.dcm"));
    let options = AttributeOptions::default().with_report_errors(true);
    let mut reader =
        AttributeReader::new(files.1.clone(), columns(&["PatientID"]), options).unwrap();
    let batch = reader.next().unwrap().unwrap();
    assert!(reader.next().is_none());
    let [p1, p3] = ["P1", "P3"].map(|p| Some(p.to_owned()));
    // Nothing of the damaged file is returned, although its PatientID is intact.
    assert_eq!(texts(&batch, "PatientID"), [p1, None, p3, None]);
    let error = batch.column_by_name("error").unwrap().as_string::<i32>();
    assert!(error.is_null(0) && error.is_null(2));
    assert!(error.value(1).contains("truncated"));
    assert!(!error.value(1).contains("P2") && !error.value(1).contains(".dcm"));
    assert!(!error.value(3).is_empty());
    let file = batch.column_by_name("file").unwrap().as_string::<i32>();
    assert!(file.value(3).ends_with("missing.dcm"));
}

#[test]
fn many_files_are_split_into_batches_without_losing_any() {
    let files = Files::new(&[patient(b"P1"), patient(b"P2")]);
    let paths: Vec<_> = files.1.iter().cycle().take(2500).cloned().collect();
    let reader =
        AttributeReader::new(paths, columns(&["PatientID"]), AttributeOptions::default()).unwrap();
    let batches: Vec<_> = reader.map(Result::unwrap).collect();
    assert!(batches.len() > 1);
    let ids: Vec<_> = batches.iter().flat_map(|b| texts(b, "PatientID")).collect();
    assert_eq!(ids.len(), 2500);
    assert!(ids.chunks(2).all(|pair| pair == some(&["P1", "P2"])));
}
