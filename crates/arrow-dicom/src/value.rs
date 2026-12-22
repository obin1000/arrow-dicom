//! Exact conversion of element values to typed values.
//!
//! The dictionary decides which type an attribute gets, never the file. A value
//! that does not fit that type exactly gives an [`Issue`], never an approximation.
//! The one exception is `DS`: see [`ValueType::Float64`].

use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
use dicom_core::Tag;
use dicom_core::dictionary::{DataDictionary, DataDictionaryEntry, TagRange, VirtualVr};
use dicom_dictionary_std::StandardDataDictionary;

use crate::Vr;
use crate::batch::little_endian;
use crate::multiplicity::MULTIPLICITIES;
use crate::parse::Element;
use crate::text::{self, Charset, TextStatus};

/// Type that the values of an attribute are converted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueType {
    /// Decoded text.
    Text,
    /// `US`.
    UInt16,
    /// `UL`.
    UInt32,
    /// `UV`.
    UInt64,
    /// `SS`.
    Int16,
    /// `SL`, `IS`, and attributes that may be `US` or `SS`.
    Int32,
    /// `SV`.
    Int64,
    /// `FL`.
    Float32,
    /// `FD` and `DS`. A `DS` of up to 15 digits is exact in the sense that its
    /// digits can be recovered. The standard allows 16, which may round.
    Float64,
    /// `AT`, as `0xGGGGEEEE`.
    Tag,
    /// `DA`, as days since 1 January 1970.
    Date,
    /// `TM`, as microseconds since midnight.
    Time,
    /// Bytes, with numbers in little endian. Never split into several values.
    Binary,
}

/// Why a value could not be converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Issue {
    /// Not a valid number, date or time.
    InvalidValue,
    /// A time without minutes or seconds.
    PartialValue,
    /// A valid value that does not fit the type.
    OutOfRange,
    /// More or fewer values than the dictionary allows.
    WrongMultiplicity,
    /// Stored with a VR that cannot be converted exactly.
    UnexpectedVr,
    /// The file does not settle which of two VRs applies.
    AmbiguousVr,
    /// See [`TextStatus::InvalidBytes`].
    InvalidBytes,
    /// See [`TextStatus::UnsupportedCharset`].
    UnsupportedCharset,
}

impl Issue {
    /// Name used in Arrow data.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidValue => "invalid_value",
            Self::PartialValue => "partial_value",
            Self::OutOfRange => "out_of_range",
            Self::WrongMultiplicity => "wrong_multiplicity",
            Self::UnexpectedVr => "unexpected_vr",
            Self::AmbiguousVr => "ambiguous_vr",
            Self::InvalidBytes => TextStatus::InvalidBytes.as_str(),
            Self::UnsupportedCharset => TextStatus::UnsupportedCharset.as_str(),
        }
    }
}

/// The values of one element. A component without content is `None`, or an
/// empty string in text.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Values {
    Text(Vec<String>),
    UInt16(Vec<Option<u16>>),
    UInt32(Vec<Option<u32>>),
    UInt64(Vec<Option<u64>>),
    Int16(Vec<Option<i16>>),
    Int32(Vec<Option<i32>>),
    Int64(Vec<Option<i64>>),
    Float32(Vec<Option<f32>>),
    Float64(Vec<Option<f64>>),
    Tag(Vec<Option<u32>>),
    Date(Vec<Option<i32>>),
    Time(Vec<Option<i64>>),
    Binary(Vec<u8>),
}

impl Values {
    fn len(&self) -> usize {
        match self {
            Self::Text(v) => v.len(),
            Self::UInt16(v) => v.len(),
            Self::UInt32(v) | Self::Tag(v) => v.len(),
            Self::UInt64(v) => v.len(),
            Self::Int16(v) => v.len(),
            Self::Int32(v) | Self::Date(v) => v.len(),
            Self::Int64(v) | Self::Time(v) => v.len(),
            Self::Float32(v) => v.len(),
            Self::Float64(v) => v.len(),
            Self::Binary(_) => 1,
        }
    }
}

/// How many values an attribute may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Multiplicity {
    low: usize,
    /// `None` if there is no limit.
    high: Option<usize>,
    step: usize,
}

impl Multiplicity {
    const ONE: Self = Self { low: 1, high: Some(1), step: 1 };

    /// Whether the attribute always has exactly one value.
    pub fn is_one(self) -> bool {
        self == Self::ONE
    }

    /// Whether `count` values are allowed.
    pub fn allows(self, count: usize) -> bool {
        self.high.is_none_or(|high| count <= high)
            && count.checked_sub(self.low).and_then(|n| n.checked_rem(self.step)) == Some(0)
    }
}

/// What the dictionary says about an attribute that can hold values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribute {
    /// Attribute tag.
    pub tag: Tag,
    /// Type its values are converted to.
    pub value_type: ValueType,
    /// How many values it may have. Always one for [`ValueType::Binary`].
    pub multiplicity: Multiplicity,
}

impl Attribute {
    /// Look up an attribute.
    ///
    /// Returns `None` for sequences, for tags that are private or unknown, and for
    /// attributes that stand for a range of tags, such as those of overlays.
    pub fn from_tag(tag: Tag) -> Option<Self> {
        let entry = StandardDataDictionary.by_tag(tag)?;
        if entry.tag_range() != TagRange::Single(tag) {
            return None;
        }
        let value_type = match entry.vr() {
            VirtualVr::Exact(vr) => value_type(vr.into())?,
            VirtualVr::Xs => ValueType::Int32,
            _ => ValueType::Binary,
        };
        let key = (u32::from(tag.group()) << 16) | u32::from(tag.element());
        let multiplicity = match MULTIPLICITIES.binary_search_by_key(&key, |entry| entry.0) {
            Ok(index) if value_type != ValueType::Binary => {
                let &(_, low, high, step) = MULTIPLICITIES.get(index)?;
                Multiplicity {
                    low: low.into(),
                    high: (high != 0).then_some(high.into()),
                    step: step.into(),
                }
            }
            _ => Multiplicity::ONE,
        };
        Some(Self { tag, value_type, multiplicity })
    }

    /// Convert the value of an element with this attribute's tag.
    ///
    /// `charset` is the character set in effect. The result is `None` if the
    /// element is empty.
    pub fn convert(
        &self,
        element: &Element<'_>,
        charset: Charset,
    ) -> Result<Option<Values>, Issue> {
        // Sequences and encapsulated pixel data have no value of their own.
        let Some(value) = element.value else {
            return Err(Issue::UnexpectedVr);
        };
        if value.is_empty() {
            return Ok(None);
        }
        let values = match self.value_type {
            ValueType::Text => Values::Text(components(element.vr, value, charset)?),
            ValueType::Binary => binary(element)?,
            ValueType::Date if element.vr == Vr::Da => Values::Date(parse(element, date)?),
            ValueType::Time if element.vr == Vr::Tm => Values::Time(parse(element, time)?),
            ValueType::Tag if element.vr == Vr::At => Values::Tag(tags(element)),
            ValueType::Date | ValueType::Time | ValueType::Tag => return Err(Issue::UnexpectedVr),
            ValueType::Float32 if element.vr == Vr::Fl => {
                Values::Float32(numbers(element, f32::from_le_bytes))
            }
            ValueType::Float32 => return Err(Issue::UnexpectedVr),
            ValueType::Float64 => Values::Float64(match element.vr {
                Vr::Ds => parse(element, decimal)?,
                Vr::Fd => numbers(element, f64::from_le_bytes),
                Vr::Fl => numbers(element, |b| f64::from(f32::from_le_bytes(b))),
                _ => return Err(Issue::UnexpectedVr),
            }),
            ValueType::UInt16 => Values::UInt16(integers(element)?),
            ValueType::UInt32 => Values::UInt32(integers(element)?),
            ValueType::UInt64 => Values::UInt64(integers(element)?),
            ValueType::Int16 => Values::Int16(integers(element)?),
            ValueType::Int32 => Values::Int32(integers(element)?),
            ValueType::Int64 => Values::Int64(integers(element)?),
        };
        if let Values::Int32(numbers) = &values
            && element.vr == Vr::Ss
            && is_lookup_table_descriptor(self.tag)
            && numbers.first().is_some_and(|n| n.is_some_and(i32::is_negative))
        {
            // PS3.3 C.7.6.3.1.5: the first number is a count, whatever the VR says.
            return Err(Issue::AmbiguousVr);
        }
        // A value of only padding, which is as good as empty.
        if values == Values::Text(vec![String::new()]) || is_single_none(&values) {
            return Ok(None);
        }
        if !self.multiplicity.allows(values.len()) {
            return Err(Issue::WrongMultiplicity);
        }
        Ok(Some(values))
    }
}

fn is_single_none(values: &Values) -> bool {
    match values {
        Values::Int32(v) | Values::Date(v) => v == &[None],
        Values::Float64(v) => v == &[None],
        Values::Time(v) => v == &[None],
        _ => false,
    }
}

fn value_type(vr: Vr) -> Option<ValueType> {
    use Vr::*;
    Some(match vr {
        // DT stays text: values with and without a time zone do not mix.
        Ae | As | Cs | Dt | Lo | Lt | Pn | Sh | St | Uc | Ui | Ur | Ut => ValueType::Text,
        Us => ValueType::UInt16,
        Ul => ValueType::UInt32,
        Uv => ValueType::UInt64,
        Ss => ValueType::Int16,
        Sl | Is | UsOrSs => ValueType::Int32,
        Sv => ValueType::Int64,
        Fl => ValueType::Float32,
        Fd | Ds => ValueType::Float64,
        At => ValueType::Tag,
        Da => ValueType::Date,
        Tm => ValueType::Time,
        Ob | Od | Of | Ol | Ov | Ow | Un | ObOrOw | UsOrOw => ValueType::Binary,
        Sq => return None,
    })
}

/// LUT descriptors: number of entries, first value mapped, bits per entry.
fn is_lookup_table_descriptor(tag: Tag) -> bool {
    matches!(tag, Tag(0x0028, 0x1100..=0x1103 | 0x1111..=0x1113 | 0x3002))
}

/// Decode text and split it into its values, without the padding of each.
fn components(vr: Vr, value: &[u8], charset: Charset) -> Result<Vec<String>, Issue> {
    let text = match text::decode(vr, value, charset) {
        Some((Some(text), _)) => text,
        Some((None, TextStatus::InvalidBytes)) => return Err(Issue::InvalidBytes),
        Some((None, _)) => return Err(Issue::UnsupportedCharset),
        None => return Err(Issue::UnexpectedVr),
    };
    // In these a backslash is an ordinary character (PS3.5 6.4).
    if matches!(vr, Vr::Lt | Vr::St | Vr::Ut | Vr::Ur) {
        return Ok(vec![text]);
    }
    Ok(text.split('\\').map(|t| t.trim_end_matches([' ', '\0']).to_owned()).collect())
}

/// Convert each component of a text value. Spaces around it have no meaning.
fn parse<T>(
    element: &Element<'_>,
    convert: fn(&str) -> Result<T, Issue>,
) -> Result<Vec<Option<T>>, Issue> {
    let value = element.value.unwrap_or_default();
    components(element.vr, value, Charset::Ascii)?
        .iter()
        .map(|text| text.trim_matches(' '))
        .map(|text| if text.is_empty() { Ok(None) } else { convert(text).map(Some) })
        .collect()
}

/// Split a binary value into numbers. The parser has checked its length.
fn numbers<const N: usize, T>(element: &Element<'_>, convert: fn([u8; N]) -> T) -> Vec<Option<T>> {
    let value = little_endian(element);
    value.as_chunks().0.iter().map(|&chunk| Some(convert(chunk))).collect()
}

/// Convert any integer VR to any integer type, as long as every value fits.
fn integers<T: TryFrom<i128>>(element: &Element<'_>) -> Result<Vec<Option<T>>, Issue> {
    let wide = match element.vr {
        Vr::Us => numbers(element, |b| i128::from(u16::from_le_bytes(b))),
        Vr::Ul => numbers(element, |b| i128::from(u32::from_le_bytes(b))),
        Vr::Uv => numbers(element, |b| i128::from(u64::from_le_bytes(b))),
        Vr::Ss => numbers(element, |b| i128::from(i16::from_le_bytes(b))),
        Vr::Sl => numbers(element, |b| i128::from(i32::from_le_bytes(b))),
        Vr::Sv => numbers(element, |b| i128::from(i64::from_le_bytes(b))),
        Vr::Is => parse(element, integer)?,
        Vr::UsOrSs => return Err(Issue::AmbiguousVr),
        _ => return Err(Issue::UnexpectedVr),
    };
    wide.into_iter()
        .map(|n| n.map(T::try_from).transpose().map_err(|_| Issue::OutOfRange))
        .collect()
}

fn tags(element: &Element<'_>) -> Vec<Option<u32>> {
    numbers(element, |[g0, g1, e0, e1]: [u8; 4]| u32::from_be_bytes([g1, g0, e1, e0]))
}

fn binary(element: &Element<'_>) -> Result<Values, Issue> {
    use Vr::*;
    // US and SS because lookup table data may be US or OW.
    if !matches!(element.vr, Ob | Od | Of | Ol | Ov | Ow | Un | ObOrOw | UsOrOw | Us | Ss) {
        return Err(Issue::UnexpectedVr);
    }
    Ok(Values::Binary(little_endian(element).into_owned()))
}

fn integer(text: &str) -> Result<i128, Issue> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Issue::InvalidValue);
    }
    text.parse().map_err(|_| Issue::OutOfRange)
}

fn decimal(text: &str) -> Result<f64, Issue> {
    // Rust also accepts words such as "inf" and "nan", which DICOM does not have.
    if !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E')) {
        return Err(Issue::InvalidValue);
    }
    let number: f64 = text.parse().map_err(|_| Issue::InvalidValue)?;
    let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
    let is_zero = !mantissa.bytes().any(|b| matches!(b, b'1'..=b'9'));
    // Too large becomes infinite, and too small loses digits or becomes zero.
    if number.is_normal() || is_zero { Ok(number) } else { Err(Issue::OutOfRange) }
}

/// Parse text of only ASCII digits.
fn digits(text: &str) -> Result<u32, Issue> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Issue::InvalidValue);
    }
    text.parse().map_err(|_| Issue::InvalidValue)
}

fn date(text: &str) -> Result<i32, Issue> {
    let (year, month, day) = match text.len() {
        8 => (text.get(..4), text.get(4..6), text.get(6..)),
        // The form used before DICOM 3.0 (PS3.5 6.2, note on DA).
        10 if text.get(4..5) == Some(".") && text.get(7..8) == Some(".") => {
            (text.get(..4), text.get(5..7), text.get(8..))
        }
        _ => return Err(Issue::InvalidValue),
    };
    let part = |text: Option<&str>| digits(text.unwrap_or_default());
    let year = i32::try_from(part(year)?).map_err(|_| Issue::InvalidValue)?;
    NaiveDate::from_ymd_opt(year, part(month)?, part(day)?)
        .and_then(|date| date.num_days_from_ce().checked_sub(DAYS_TO_1970))
        .ok_or(Issue::InvalidValue)
}

/// Days from 31 December of the year before 1 to 1 January 1970.
const DAYS_TO_1970: i32 = 719_163;

fn time(text: &str) -> Result<i64, Issue> {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    // With colons is the form used before DICOM 3.0 (PS3.5 6.2, note on TM).
    let bare;
    let whole = match (whole.len(), whole.get(2..3), whole.get(5..6)) {
        (8, Some(":"), Some(":")) | (5, Some(":"), _) => {
            bare = whole.replace(':', "");
            &bare
        }
        _ => whole,
    };
    let part = |from: usize| match whole.get(from..from.saturating_add(2)) {
        Some(text) => digits(text).map(Some),
        None => Ok(None),
    };
    let (hour, minute, second) = (part(0)?, part(2)?, part(4)?);
    let partial = match whole.len() {
        6 => false,
        2 | 4 if fraction.is_none() => true,
        _ => return Err(Issue::InvalidValue),
    };
    let hour = hour.unwrap_or_default();
    let minute = minute.unwrap_or_default();
    let second = second.unwrap_or_default();
    let micros = match fraction {
        Some(f) if f.len() <= 6 => digits(f).and_then(|_| digits(&format!("{f:0<6}")))?,
        Some(_) => return Err(Issue::InvalidValue),
        None => 0,
    };
    // A leap second is valid, but a time of day has no place for it.
    let is_leap = second == 60;
    let second = if is_leap { 59 } else { second };
    let time =
        NaiveTime::from_hms_micro_opt(hour, minute, second, micros).ok_or(Issue::InvalidValue)?;
    if partial {
        return Err(Issue::PartialValue);
    }
    if is_leap {
        return Err(Issue::OutOfRange);
    }
    let seconds = i64::from(time.num_seconds_from_midnight());
    seconds
        .checked_mul(1_000_000)
        .and_then(|n| n.checked_add(micros.into()))
        .ok_or(Issue::InvalidValue)
}
