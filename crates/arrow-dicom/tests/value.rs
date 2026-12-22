//! Conversion of values, checked against the rules in PS3.5.
#![allow(clippy::restriction, clippy::pedantic, missing_docs)] // the strict lints are for library code

use arrow_dicom::Vr;
use arrow_dicom::parse::{Element, Encoding};
use arrow_dicom::text::Charset;
use arrow_dicom::value::{Attribute, Issue, ValueType, Values};
use dicom_core::Tag;
use proptest::prelude::*;

const ROWS: Tag = Tag(0x0028, 0x0010);
const STUDY_DATE: Tag = Tag(0x0008, 0x0020);
const STUDY_TIME: Tag = Tag(0x0008, 0x0030);
const PATIENT_ID: Tag = Tag(0x0010, 0x0020);
const SLICE_THICKNESS: Tag = Tag(0x0018, 0x0050);
const PIXEL_SPACING: Tag = Tag(0x0028, 0x0030);
const IMAGE_TYPE: Tag = Tag(0x0008, 0x0008);
const INSTANCE_NUMBER: Tag = Tag(0x0020, 0x0013);
const SMALLEST_VALUE: Tag = Tag(0x0028, 0x0106);
const LUT_DESCRIPTOR: Tag = Tag(0x0028, 0x3002);
const LUT_DATA: Tag = Tag(0x0028, 0x3006);

fn convert_in(big_endian: bool, tag: Tag, vr: Vr, value: &[u8]) -> Result<Option<Values>, Issue> {
    let element = Element {
        offset: 0,
        tag,
        vr,
        length: Some(value.len() as u32),
        value: Some(value),
        encoding: Encoding { explicit_vr: true, big_endian },
        deviations: Default::default(),
    };
    Attribute::from_tag(tag).unwrap().convert(&element, Charset::Latin1)
}

fn convert(tag: Tag, vr: Vr, value: impl AsRef<[u8]>) -> Result<Option<Values>, Issue> {
    convert_in(false, tag, vr, value.as_ref())
}

fn text(values: &[&str]) -> Result<Option<Values>, Issue> {
    Ok(Some(Values::Text(values.iter().map(|s| s.to_string()).collect())))
}

#[test]
fn the_dictionary_decides_type_and_multiplicity() {
    let get = |tag| Attribute::from_tag(tag).unwrap();
    assert_eq!(get(ROWS).value_type, ValueType::UInt16);
    assert!(get(ROWS).multiplicity.is_one());
    let spacing = get(PIXEL_SPACING);
    assert_eq!(spacing.value_type, ValueType::Float64);
    assert!([0, 1, 3].iter().all(|&n| !spacing.multiplicity.allows(n)));
    assert!(spacing.multiplicity.allows(2));
    // 2-n
    assert!(!get(IMAGE_TYPE).multiplicity.allows(1));
    assert!(get(IMAGE_TYPE).multiplicity.allows(17));
    // 2-2n
    let pairs = get(Tag(0x0018, 0x1620)).multiplicity;
    assert!(pairs.allows(4) && !pairs.allows(3));
    // Binary data is never split, whatever the dictionary says.
    assert!(get(LUT_DATA).multiplicity.is_one());

    let sequence = Tag(0x0008, 0x1140);
    let private = Tag(0x0009, 0x1001);
    let overlay_rows = Tag(0x6000, 0x0010);
    let group_length = Tag(0x0008, 0x0000);
    for tag in [sequence, private, overlay_rows, group_length] {
        assert_eq!(Attribute::from_tag(tag), None, "{tag}");
    }
}

#[test]
fn text_is_split_only_where_the_standard_does() {
    assert_eq!(convert(PATIENT_ID, Vr::Lo, "P1 "), text(&["P1"]));
    assert_eq!(convert(PATIENT_ID, Vr::Lo, b"M\xFC"), text(&["Mü"]));
    // SH holds the same text as LO.
    assert_eq!(convert(PATIENT_ID, Vr::Sh, "P1"), text(&["P1"]));
    assert_eq!(convert(PATIENT_ID, Vr::Lo, "P1\\P2"), Err(Issue::WrongMultiplicity));
    assert_eq!(convert(IMAGE_TYPE, Vr::Cs, "ORIGINAL \\PRIMARY"), text(&["ORIGINAL", "PRIMARY"]));
    assert_eq!(convert(IMAGE_TYPE, Vr::Cs, "DERIVED"), Err(Issue::WrongMultiplicity));
    assert_eq!(convert(IMAGE_TYPE, Vr::Cs, "A\\\\B "), text(&["A", "", "B"]));
    // A path in Image Comments (LT) is one text.
    assert_eq!(convert(Tag(0x0020, 0x4000), Vr::Lt, "C:\\new"), text(&["C:\\new"]));
    assert_eq!(convert(PATIENT_ID, Vr::Un, "P1"), Err(Issue::UnexpectedVr));
    assert_eq!(convert(IMAGE_TYPE, Vr::Cs, b"A\\\xFC "), Err(Issue::InvalidBytes));
}

#[test]
fn empty_is_not_an_issue() {
    for (tag, vr) in [
        (ROWS, Vr::Us),
        (PATIENT_ID, Vr::Lo),
        (STUDY_DATE, Vr::Da),
        (STUDY_TIME, Vr::Tm),
        (SLICE_THICKNESS, Vr::Ds),
        (PIXEL_SPACING, Vr::Ds),
        (INSTANCE_NUMBER, Vr::Is),
        (LUT_DATA, Vr::Ow),
        (PATIENT_ID, Vr::Un),
    ] {
        assert_eq!(convert(tag, vr, ""), Ok(None), "{tag}");
        if !matches!(vr, Vr::Us | Vr::Ow | Vr::Un) {
            assert_eq!(convert(tag, vr, "  "), Ok(None), "{tag} padding");
        }
    }
}

#[test]
fn integers_convert_only_if_they_fit() {
    let is = |s: &str| convert(INSTANCE_NUMBER, Vr::Is, s);
    let int = |n| Ok(Some(Values::Int32(vec![Some(n)])));
    assert_eq!(is(" 12 "), int(12));
    assert_eq!(is("+7"), int(7));
    assert_eq!(is("-007"), int(-7));
    assert_eq!(is("-2147483648"), int(i32::MIN));
    assert_eq!(is("2147483648"), Err(Issue::OutOfRange));
    assert_eq!(is(&"9".repeat(60)), Err(Issue::OutOfRange));
    for bad in ["1A", "1.0", "+", "--1", "1 2", "0x1"] {
        assert_eq!(is(bad), Err(Issue::InvalidValue), "{bad}");
    }

    assert_eq!(convert(ROWS, Vr::Us, [0, 2]), Ok(Some(Values::UInt16(vec![Some(512)]))));
    assert_eq!(convert_in(true, ROWS, Vr::Us, &[2, 0]), Ok(Some(Values::UInt16(vec![Some(512)]))));
    assert_eq!(convert(ROWS, Vr::Us, [0, 2, 0, 2]), Err(Issue::WrongMultiplicity));
    assert_eq!(convert(ROWS, Vr::Ul, [0, 2, 0, 0]), Ok(Some(Values::UInt16(vec![Some(512)]))));
    assert_eq!(convert(ROWS, Vr::Ul, [0, 0, 1, 0]), Err(Issue::OutOfRange));
    assert_eq!(convert(ROWS, Vr::Ss, [0xFF, 0xFF]), Err(Issue::OutOfRange));
    assert_eq!(convert(ROWS, Vr::Ds, "512 "), Err(Issue::UnexpectedVr));
}

#[test]
fn signed_or_unsigned_follows_the_file() {
    let raw = [0xFB, 0xFF];
    let int = |n| Ok(Some(Values::Int32(vec![Some(n)])));
    assert_eq!(convert(SMALLEST_VALUE, Vr::Ss, raw), int(-5));
    assert_eq!(convert(SMALLEST_VALUE, Vr::Us, raw), int(65531));
    assert_eq!(convert(SMALLEST_VALUE, Vr::UsOrSs, raw), Err(Issue::AmbiguousVr));

    // The first number of a LUT descriptor is a count, also when stored as SS.
    let descriptor = [0x00, 0x90, 0x00, 0x80, 16, 0];
    let numbers = |a| Ok(Some(Values::Int32(vec![Some(a), Some(32768), Some(16)])));
    assert_eq!(convert(LUT_DESCRIPTOR, Vr::Us, descriptor), numbers(0x9000));
    assert_eq!(convert(LUT_DESCRIPTOR, Vr::Ss, descriptor), Err(Issue::AmbiguousVr));
}

#[test]
fn decimals() {
    let ds = |s: &str| convert(SLICE_THICKNESS, Vr::Ds, s);
    let float = |n| Ok(Some(Values::Float64(vec![Some(n)])));
    assert_eq!(ds("1.25"), float(1.25));
    assert_eq!(ds(" -1.5E-3 "), float(-0.0015));
    assert_eq!(ds("+.5"), float(0.5));
    assert_eq!(ds("5."), float(5.0));
    assert_eq!(ds("0E-999"), float(0.0));
    for bad in ["inf", "nan", "1,5", "1.2.3", "E5", "-", ".", "0x10", "1 2"] {
        assert_eq!(ds(bad), Err(Issue::InvalidValue), "{bad}");
    }
    for beyond in ["1E999", "-1E999", "1E-999", "1.2345E-320"] {
        assert_eq!(ds(beyond), Err(Issue::OutOfRange), "{beyond}");
    }
    assert_eq!(
        convert(PIXEL_SPACING, Vr::Ds, "0.5\\ 0.25"),
        Ok(Some(Values::Float64(vec![Some(0.5), Some(0.25)])))
    );
    assert_eq!(
        convert(PIXEL_SPACING, Vr::Ds, "0.5\\"),
        Ok(Some(Values::Float64(vec![Some(0.5), None])))
    );
    assert_eq!(convert(PIXEL_SPACING, Vr::Ds, "0.5 "), Err(Issue::WrongMultiplicity));
    assert_eq!(convert(PIXEL_SPACING, Vr::Fd, 1.5f64.to_le_bytes()), Err(Issue::WrongMultiplicity));
    assert_eq!(convert(SLICE_THICKNESS, Vr::Fl, 1.5f32.to_le_bytes()), float(1.5));
}

#[test]
fn dates() {
    let da = |s: &str| convert(STUDY_DATE, Vr::Da, s);
    let days = |n| Ok(Some(Values::Date(vec![Some(n)])));
    assert_eq!(da("19700101"), days(0));
    assert_eq!(da("19691231"), days(-1));
    assert_eq!(da("20000229"), days(11016));
    assert_eq!(da("1997.04.24"), days(9975));
    for bad in
        ["19000229", "20231301", "20230100", "2023", "202301", "2023-01-01", "2023010", "+2230101"]
    {
        assert_eq!(da(bad), Err(Issue::InvalidValue), "{bad}");
    }
    assert_eq!(convert(STUDY_DATE, Vr::Lo, "19700101"), Err(Issue::UnexpectedVr));
}

#[test]
fn times() {
    let tm = |s: &str| convert(STUDY_TIME, Vr::Tm, s);
    let micros = |n| Ok(Some(Values::Time(vec![Some(n)])));
    assert_eq!(tm("000000"), micros(0));
    assert_eq!(tm("235959.999999 "), micros(86_399_999_999));
    assert_eq!(tm("010203.5"), micros(3_723_500_000));
    assert_eq!(tm("14:04:38"), micros(50_678_000_000));
    assert_eq!(tm("14:04:38.25"), micros(50_678_250_000));
    for partial in ["14", "1404", "14:04"] {
        assert_eq!(tm(partial), Err(Issue::PartialValue), "{partial}");
    }
    assert_eq!(tm("235960"), Err(Issue::OutOfRange));
    for bad in [
        "24",
        "2460",
        "146000",
        "240000",
        "1404.5",
        "1",
        "140",
        "140438.",
        "140438.1234567",
        "14-04-38",
        "1404:38",
    ] {
        assert_eq!(tm(bad), Err(Issue::InvalidValue), "{bad}");
    }
}

#[test]
fn binary_data_is_kept_whole() {
    let bytes = |b: &[u8]| Ok(Some(Values::Binary(b.to_vec())));
    assert_eq!(convert(LUT_DATA, Vr::Ow, [1, 0, 2, 0]), bytes(&[1, 0, 2, 0]));
    assert_eq!(convert_in(true, LUT_DATA, Vr::Us, &[0, 1, 0, 2]), bytes(&[1, 0, 2, 0]));
    let pointer = Tag(0x0028, 0x0009);
    assert_eq!(
        convert(pointer, Vr::At, [0x18, 0x00, 0x63, 0x10]),
        Ok(Some(Values::Tag(vec![Some(0x0018_1063)])))
    );
    assert_eq!(
        convert_in(true, pointer, Vr::At, &[0x00, 0x18, 0x10, 0x63]),
        Ok(Some(Values::Tag(vec![Some(0x0018_1063)])))
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// The digits of a decimal string of up to 15 digits survive conversion.
    #[test]
    fn decimals_of_15_digits_can_be_recovered(digits in 1u64..1_000_000_000_000_000, shift in 0usize..15) {
        let text = format!("{digits}E-{shift}");
        prop_assume!(text.len() <= 64);
        let Ok(Some(Values::Float64(v))) = convert(SLICE_THICKNESS, Vr::Ds, &text) else {
            panic!("{text}");
        };
        let shown = format!("{:.*e}", digits.to_string().len() - 1, v[0].unwrap());
        let mantissa: String = shown.split('e').next().unwrap().replace('.', "");
        prop_assert_eq!(mantissa, digits.to_string());
    }

    #[test]
    fn dates_match_an_independent_calendar(year in 1u32..9999, day in 0u32..365) {
        // Walk from 1 January, instead of using the calendar library.
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        let (mut month, mut rest) = (0, day);
        while rest >= months[month] { rest -= months[month]; month += 1; }
        let y = i64::from(year) - 1;
        let days = y * 365 + y / 4 - y / 100 + y / 400 + i64::from(day) - 719_162;
        let text = format!("{year:04}{:02}{:02}", month + 1, rest + 1);
        prop_assert_eq!(convert(STUDY_DATE, Vr::Da, &text), Ok(Some(Values::Date(vec![Some(days as i32)]))));
    }

    #[test]
    fn any_bytes_give_a_value_or_an_issue(bytes in prop::collection::vec(any::<u8>(), 0..40), which in 0usize..6) {
        let (tag, vr) = [
            (STUDY_DATE, Vr::Da), (STUDY_TIME, Vr::Tm), (SLICE_THICKNESS, Vr::Ds),
            (INSTANCE_NUMBER, Vr::Is), (PATIENT_ID, Vr::Lo), (IMAGE_TYPE, Vr::Cs),
        ][which];
        let _ = convert(tag, vr, bytes);
    }
}
