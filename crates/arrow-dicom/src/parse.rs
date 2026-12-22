//! Zero-copy, non-recursive parser for DICOM files (PS3.5 and PS3.10).
//!
//! [`Parser`] turns the bytes of a file into a flat series of [`Event`]s that
//! borrow from the input. It is stricter than most readers: when a file breaks
//! a structural rule it stops, because carrying on would mean guessing where
//! the next element starts.
//!
//! [`Parser::tolerant`] accepts the [`Deviation`]s for which no such guess is
//! needed, and reports them on the elements concerned.

use std::collections::HashSet;

use dicom_core::Tag;
use dicom_core::dictionary::{DataDictionary, DataDictionaryEntry, VirtualVr};
use dicom_dictionary_std::StandardDataDictionary;

use crate::Vr;
use crate::deviation::{Deviation, Deviations};
use crate::error::{ParseError, ParseErrorKind as Kind};

const PREAMBLE_LEN: usize = 128;
const UNDEFINED: u32 = 0xFFFF_FFFF;
const MAX_FRAMES: usize = 128;

const ITEM: Tag = Tag(0xFFFE, 0xE000);
const ITEM_END: Tag = Tag(0xFFFE, 0xE00D);
const SEQUENCE_END: Tag = Tag(0xFFFE, 0xE0DD);
const META_GROUP_LENGTH: Tag = Tag(0x0002, 0x0000);
const TRANSFER_SYNTAX: Tag = Tag(0x0002, 0x0010);
/// Specific Character Set (0008,0005).
pub const SPECIFIC_CHARACTER_SET: Tag = Tag(0x0008, 0x0005);
const PIXEL_REPRESENTATION: Tag = Tag(0x0028, 0x0103);
/// Pixel Data (7FE0,0010).
pub const PIXEL_DATA: Tag = Tag(0x7FE0, 0x0010);

type Result<T> = std::result::Result<T, ParseError>;

/// How the elements of a data set are encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoding {
    /// VRs are written in the file rather than looked up in the dictionary.
    pub explicit_vr: bool,
    /// Tags, lengths and numeric values are big endian.
    pub big_endian: bool,
}

const EXPLICIT_LE: Encoding = Encoding { explicit_vr: true, big_endian: false };
const EXPLICIT_BE: Encoding = Encoding { explicit_vr: true, big_endian: true };
const IMPLICIT_LE: Encoding = Encoding { explicit_vr: false, big_endian: false };

/// One data element header, with its value unless it contains other elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Element<'a> {
    /// Offset of the element's tag from the start of the file.
    pub offset: u64,
    /// Attribute tag.
    pub tag: Tag,
    /// Value representation, as written or from the dictionary.
    pub vr: Vr,
    /// Length declared in the file, or `None` if undefined.
    pub length: Option<u32>,
    /// Bytes exactly as stored. `None` for sequences and encapsulated pixel data.
    pub value: Option<&'a [u8]>,
    /// Encoding needed to interpret `value`.
    pub encoding: Encoding,
    /// Departures from the standard accepted here. Those that concern the file
    /// as a whole are on its first element.
    pub deviations: Deviations,
}

/// A step through the file's structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// An element holding a plain value.
    Element(Element<'a>),
    /// A sequence. Items follow until the matching `SequenceEnd`.
    SequenceStart(Element<'a>),
    /// Encapsulated pixel data. Fragments follow until the matching `SequenceEnd`.
    FragmentsStart(Element<'a>),
    /// A sequence item, holding a nested data set.
    ItemStart,
    /// End of the current item.
    ItemEnd,
    /// End of the current sequence or fragments.
    SequenceEnd,
    /// Encapsulated pixel data item. The first is the Basic Offset Table.
    Fragment {
        /// Offset of the item tag from the start of the file.
        offset: u64,
        /// Bytes exactly as stored.
        value: &'a [u8],
        /// Departures from the standard accepted here.
        deviations: Deviations,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    DataSet,
    Sequence,
    Fragments,
}

#[derive(Debug, Clone, Copy)]
struct Frame {
    kind: FrameKind,
    encoding: Encoding,
    /// Where the contents start, which identifies the data set.
    start: usize,
    /// Nothing in this frame may extend past this position.
    limit: usize,
    /// The frame ends at a delimiter instead of at `limit`.
    undefined_length: bool,
    highest_tag: Option<Tag>,
    /// Pixel Representation in scope, inherited by nested data sets.
    signed_pixels: Option<bool>,
}

/// Iterator over the [`Event`]s of one DICOM file, including its file meta group.
///
/// Iteration stops after the first error.
#[derive(Debug)]
pub struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    stack: Vec<Frame>,
    in_meta: bool,
    transfer_syntax: Option<&'a [u8]>,
    encapsulated: bool,
    done: bool,
    tolerant: bool,
    /// Tolerant mode: deviations of the file as a whole, for the first element.
    pending: Deviations,
    /// Tolerant mode: the encoding found when there is no transfer syntax.
    inferred: Option<Encoding>,
    /// Tolerant mode: every tag so far, with the start of its data set.
    seen: HashSet<(usize, Tag)>,
}

impl<'a> Parser<'a> {
    /// Check the preamble and file meta header of a complete file.
    pub fn new(data: &'a [u8]) -> Result<Self> {
        let mut parser = Self::at(data, 0, false);
        let Some(start) = after_marker(data) else {
            return parser.fail(PREAMBLE_LEN, Kind::NotDicom);
        };
        parser.pos = start;

        // Read the group length first: it bounds the rest of the group.
        parser.stack.push(parser.root(EXPLICIT_LE, data.len()));
        let group_length = match parser.element(start) {
            Ok(Event::Element(Element {
                tag: META_GROUP_LENGTH,
                vr: Vr::Ul,
                value: Some(v),
                ..
            })) => <[u8; 4]>::try_from(v).ok().map(u32::from_le_bytes),
            _ => None,
        };
        let Some(group_length) = group_length else {
            return parser.fail(start, Kind::MissingMetaGroupLength);
        };
        let limit = parser.end_of(parser.pos, group_length, data.len())?;
        parser.pos = start;
        parser.stack = vec![parser.root(EXPLICIT_LE, limit)];
        Ok(parser)
    }

    /// Like [`new`](Self::new), but accept and report every [`Deviation`].
    ///
    /// A file that `new` can read gives the same events here.
    pub fn tolerant(data: &'a [u8]) -> Result<Self> {
        let mut parser = Self::at(data, 0, true);
        let mut found = Deviations::default();
        let start = match (after_marker(data), data) {
            (Some(start), _) => start,
            // The file meta group, or a bare data set of either byte order.
            (None, [2, 0, ..] | [8, 0, ..] | [0, 8, ..]) => {
                found.insert(Deviation::MissingPreamble);
                0
            }
            _ => return parser.fail(PREAMBLE_LEN, Kind::NotDicom),
        };

        // The declared length may be wrong or missing. The group number is what
        // tells whether an element belongs to the meta group, so go by that.
        parser.pos = start;
        parser.stack.push(parser.root(EXPLICIT_LE, data.len()));
        let mut declared_end = None;
        while parser.stack.len() > 1 || parser.rest().starts_with(&[2, 0]) {
            let at = parser.pos;
            if let Some(Event::Element(Element {
                tag: META_GROUP_LENGTH,
                vr: Vr::Ul,
                value: Some(v),
                ..
            })) = parser.step()?
                && at == start
                && let Ok(length) = <[u8; 4]>::try_from(v)
            {
                // Past the end of the file, this is a sign of truncation.
                let length = u32::from_le_bytes(length);
                declared_end = Some(parser.end_of(parser.pos, length, data.len())?);
            }
        }
        let end = parser.pos;
        if end == start {
            found.insert(Deviation::MissingFileMeta);
        } else if declared_end.is_none() {
            found.insert(Deviation::MissingMetaGroupLength);
        } else if declared_end != Some(end) {
            found.insert(Deviation::WrongMetaGroupLength);
        }
        if parser.transfer_syntax.is_none() {
            found.insert(Deviation::MissingTransferSyntax);
            parser.inferred = Some(infer_encoding(data, end)?);
        }

        // Start over, now that the extent of the meta group is known.
        parser.pos = start;
        parser.stack = vec![parser.root(EXPLICIT_LE, end)];
        parser.seen.clear();
        parser.pending = found;
        Ok(parser)
    }

    fn at(data: &'a [u8], pos: usize, tolerant: bool) -> Self {
        Self {
            data,
            pos,
            stack: Vec::new(),
            in_meta: true,
            transfer_syntax: None,
            encapsulated: false,
            done: false,
            tolerant,
            pending: Deviations::default(),
            inferred: None,
            seen: HashSet::new(),
        }
    }

    fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or_default()
    }

    fn root(&self, encoding: Encoding, limit: usize) -> Frame {
        Frame {
            kind: FrameKind::DataSet,
            encoding,
            start: self.pos,
            limit,
            undefined_length: false,
            highest_tag: None,
            signed_pixels: None,
        }
    }

    fn step(&mut self) -> Result<Option<Event<'a>>> {
        loop {
            let Some(&frame) = self.stack.last() else {
                return Ok(None);
            };
            if self.pos == frame.limit {
                if frame.undefined_length {
                    return self.fail(self.pos, Kind::MissingDelimiter);
                }
                self.stack.pop();
                if !self.stack.is_empty() {
                    return Ok(Some(end_event(frame.kind)));
                }
                if self.in_meta {
                    self.start_data_set()?;
                    continue;
                }
                return Ok(None);
            }
            let start = self.pos;
            return match frame.kind {
                FrameKind::DataSet => self.element(start),
                FrameKind::Sequence | FrameKind::Fragments => self.item(start, frame),
            }
            .map(Some);
        }
    }

    /// Move from the file meta group to the main data set.
    fn start_data_set(&mut self) -> Result<()> {
        self.in_meta = false;
        if let Some(encoding) = self.inferred {
            self.stack.push(self.root(encoding, self.data.len()));
            return Ok(());
        }
        let Some(uid) = self.transfer_syntax else {
            return self.fail(self.pos, Kind::MissingTransferSyntax);
        };
        let uid = String::from_utf8_lossy(uid);
        let uid = uid.trim_end_matches(['\0', ' ']);
        let Some((encoding, encapsulated)) = transfer_syntax_encoding(uid) else {
            return self.fail(self.pos, Kind::UnsupportedTransferSyntax(uid.to_owned()));
        };
        self.encapsulated = encapsulated;
        self.stack.push(self.root(encoding, self.data.len()));
        Ok(())
    }

    /// Read an element header, and its value if it has a plain one.
    fn element(&mut self, start: usize) -> Result<Event<'a>> {
        let Some(&frame) = self.stack.last() else {
            return self.fail(start, Kind::MissingDelimiter);
        };
        let encoding = frame.encoding;
        let tag = self.tag(encoding)?;
        if tag == ITEM_END && frame.undefined_length {
            return self.delimiter(start, tag, frame);
        }
        if tag.group() == 0xFFFE {
            return self.fail(start, Kind::UnexpectedTag(tag));
        }
        if self.in_meta != (tag.group() == 0x0002) {
            return self.fail(start, Kind::WrongMetaGroupLength);
        }
        let mut deviations = std::mem::take(&mut self.pending);
        let duplicate = self.tolerant && !self.seen.insert((frame.start, tag));
        let misplaced = frame.highest_tag.is_some_and(|highest| highest >= tag);
        if misplaced {
            // These decide how other elements are read, possibly earlier ones.
            let decisive =
                matches!(tag, TRANSFER_SYNTAX | SPECIFIC_CHARACTER_SET | PIXEL_REPRESENTATION);
            if !self.tolerant || decisive {
                return self.fail(start, Kind::TagOrder(tag));
            }
            deviations.insert(if duplicate {
                Deviation::DuplicateTag
            } else {
                Deviation::TagOrder
            });
        }

        let (vr, length) = if encoding.explicit_vr {
            let vr_bytes = self.array::<2>()?;
            let Some(vr) = Vr::from_bytes(vr_bytes) else {
                return self.fail(start, Kind::UnknownVr(tag));
            };
            if vr.has_long_length() {
                self.array::<2>()?; // reserved, not to be interpreted
                (vr, self.u32(encoding)?)
            } else {
                (vr, u32::from(self.u16(encoding)?))
            }
        } else {
            (implicit_vr(tag, frame.signed_pixels), self.u32(encoding)?)
        };

        // An implicit VR header has nothing to show that it really is one. An
        // unknown tag in the wrong place more likely means that a wrong length
        // led us into the middle of a value.
        if misplaced && !encoding.explicit_vr && (vr == Vr::Un || tag.element() == 0) {
            return self.fail(start, Kind::TagOrder(tag));
        }

        if let Some(top) = self.stack.last_mut() {
            top.highest_tag = top.highest_tag.max(Some(tag));
        }
        let mut element = Element {
            offset: to_u64(start),
            tag,
            vr,
            length: (length != UNDEFINED).then_some(length),
            value: None,
            encoding,
            deviations,
        };

        if length == UNDEFINED {
            return match vr {
                Vr::Sq => {
                    self.push(start, FrameKind::Sequence, encoding, None)?;
                    Ok(Event::SequenceStart(element))
                }
                // PS3.5 6.2.2: always implicit VR little endian inside.
                Vr::Un => {
                    self.push(start, FrameKind::Sequence, IMPLICIT_LE, None)?;
                    Ok(Event::SequenceStart(element))
                }
                Vr::Ob | Vr::Ow if tag == PIXEL_DATA && self.encapsulated => {
                    self.push(start, FrameKind::Fragments, encoding, None)?;
                    Ok(Event::FragmentsStart(element))
                }
                _ => self.fail(start, Kind::UndefinedLength(tag)),
            };
        }

        let end = self.end_of(self.pos, length, frame.limit)?;
        let word = to_u32(vr.word_size());
        // Little endian OW needs no swapping, so an odd byte is no problem.
        let is_bytes = word == 1 || (vr == Vr::Ow && !encoding.big_endian);
        if length % 2 != 0 && self.tolerant && is_bytes {
            element.deviations.insert(Deviation::OddLength);
        } else if length % 2 != 0 || length.checked_rem(word) != Some(0) {
            return self.fail(start, Kind::InvalidLength { tag, length });
        }
        if vr == Vr::Sq {
            self.push(start, FrameKind::Sequence, encoding, Some(end))?;
            return Ok(Event::SequenceStart(element));
        }

        let value = self.data.get(self.pos..end).unwrap_or_default();
        self.pos = end;
        element.value = Some(value);
        if self.in_meta && tag == TRANSFER_SYNTAX {
            self.transfer_syntax = Some(value);
        }
        if tag == PIXEL_REPRESENTATION
            && let Ok(raw) = <[u8; 2]>::try_from(value)
            && let Some(top) = self.stack.last_mut()
        {
            // 0 and 1 are the only defined values. Others leave it unresolved.
            top.signed_pixels = match decode_u16(raw, encoding) {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            };
        }
        Ok(Event::Element(element))
    }

    /// Read an item header inside a sequence or encapsulated pixel data.
    fn item(&mut self, start: usize, frame: Frame) -> Result<Event<'a>> {
        let tag = self.tag(frame.encoding)?;
        if tag == SEQUENCE_END && frame.undefined_length {
            return self.delimiter(start, tag, frame);
        }
        if tag != ITEM {
            return self.fail(start, Kind::UnexpectedTag(tag));
        }
        let length = self.u32(frame.encoding)?;
        let end = match length {
            UNDEFINED => None,
            _ => Some(self.end_of(self.pos, length, frame.limit)?),
        };
        if frame.kind == FrameKind::Sequence {
            self.push(start, FrameKind::DataSet, frame.encoding, end)?;
            return Ok(Event::ItemStart);
        }
        let Some(end) = end else {
            return self.fail(start, Kind::UndefinedLength(tag));
        };
        let mut deviations = Deviations::default();
        if length % 2 != 0 {
            if !self.tolerant {
                return self.fail(start, Kind::InvalidLength { tag, length });
            }
            deviations.insert(Deviation::OddLength);
        }
        let value = self.data.get(self.pos..end).unwrap_or_default();
        self.pos = end;
        Ok(Event::Fragment { offset: to_u64(start), value, deviations })
    }

    fn delimiter(&mut self, start: usize, tag: Tag, frame: Frame) -> Result<Event<'a>> {
        let length = self.u32(frame.encoding)?;
        if length != 0 {
            return self.fail(start, Kind::InvalidLength { tag, length });
        }
        self.stack.pop();
        Ok(end_event(frame.kind))
    }

    /// Enter a nested structure. `end` is `None` for undefined length.
    fn push(
        &mut self,
        start: usize,
        kind: FrameKind,
        encoding: Encoding,
        end: Option<usize>,
    ) -> Result<()> {
        if self.stack.len() >= MAX_FRAMES {
            return self.fail(start, Kind::TooDeep);
        }
        let parent = self.stack.last();
        self.stack.push(Frame {
            kind,
            encoding,
            start: self.pos,
            limit: end.or(parent.map(|p| p.limit)).unwrap_or(self.data.len()),
            undefined_length: end.is_none(),
            highest_tag: None,
            signed_pixels: parent.and_then(|p| p.signed_pixels),
        });
        Ok(())
    }

    /// End position of `length` bytes at `from`, if it stays within `limit`.
    fn end_of(&self, from: usize, length: u32, limit: usize) -> Result<usize> {
        let end = usize::try_from(length).ok().and_then(|n| from.checked_add(n));
        match end {
            Some(end) if end <= limit => Ok(end),
            _ => self.fail(
                from,
                Kind::Truncated {
                    needed: u64::from(length),
                    available: to_u64(limit.saturating_sub(from)),
                },
            ),
        }
    }

    /// Take `N` header bytes without leaving the current frame.
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let limit = self.stack.last().map_or(self.data.len(), |f| f.limit);
        let end = self.end_of(self.pos, to_u32(N), limit)?;
        let bytes = self.data.get(self.pos..end).and_then(|b| b.try_into().ok());
        self.pos = end;
        Ok(bytes.unwrap_or([0; N]))
    }

    fn u16(&mut self, encoding: Encoding) -> Result<u16> {
        self.array().map(|b| decode_u16(b, encoding))
    }

    fn u32(&mut self, encoding: Encoding) -> Result<u32> {
        let bytes = self.array()?;
        Ok(if encoding.big_endian { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) })
    }

    fn tag(&mut self, encoding: Encoding) -> Result<Tag> {
        Ok(Tag(self.u16(encoding)?, self.u16(encoding)?))
    }

    fn fail<T>(&self, offset: usize, kind: Kind) -> Result<T> {
        Err(ParseError { offset: to_u64(offset), kind })
    }
}

impl<'a> Iterator for Parser<'a> {
    type Item = Result<Event<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let event = self.step().transpose();
        self.done = !matches!(event, Some(Ok(_)));
        event
    }
}

fn end_event<'a>(kind: FrameKind) -> Event<'a> {
    match kind {
        FrameKind::DataSet => Event::ItemEnd,
        FrameKind::Sequence | FrameKind::Fragments => Event::SequenceEnd,
    }
}

/// Position after the preamble and `DICM` marker, if they are there.
fn after_marker(data: &[u8]) -> Option<usize> {
    let end = PREAMBLE_LEN.saturating_add(4);
    (data.get(PREAMBLE_LEN..end) == Some(b"DICM".as_slice())).then_some(end)
}

/// Find the encoding of a data set for which the file does not state it.
///
/// Rather than judging by the first few bytes, read all of it in each encoding
/// and accept the result only if exactly one works. Encapsulated pixel data
/// never does, because its compression would remain unknown.
fn infer_encoding(data: &[u8], start: usize) -> Result<Encoding> {
    let fits = |encoding: &Encoding| {
        let mut parser = Parser::at(data, start, true);
        parser.in_meta = false;
        parser.stack.push(parser.root(*encoding, data.len()));
        // An ordinary file's data set starts in group 0008.
        let first = parser.next();
        matches!(first, Some(Ok(Event::Element(e) | Event::SequenceStart(e))) if e.tag.group() == 8)
            && parser.all(|event| event.is_ok())
    };
    let mut fitting = [EXPLICIT_LE, IMPLICIT_LE, EXPLICIT_BE].into_iter().filter(fits);
    match (fitting.next(), fitting.next()) {
        (Some(encoding), None) => Ok(encoding),
        _ => Err(ParseError { offset: to_u64(start), kind: Kind::UndeterminedEncoding }),
    }
}

fn decode_u16(bytes: [u8; 2], encoding: Encoding) -> u16 {
    if encoding.big_endian { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) }
}

fn to_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Data set encoding for a transfer syntax, and whether pixel data is encapsulated.
///
/// Returns `None` for syntaxes that compress the whole data set and for
/// anything unknown, including private syntaxes.
fn transfer_syntax_encoding(uid: &str) -> Option<(Encoding, bool)> {
    let suffix = uid.strip_prefix("1.2.840.10008.1.2")?;
    match suffix {
        "" => Some((IMPLICIT_LE, false)),
        ".1" => Some((EXPLICIT_LE, false)),
        ".2" => Some((EXPLICIT_BE, false)),
        // Deflated data set: .1.99, JPIP referenced deflate, JPIP HTJ2K deflate.
        ".1.99" | ".4.95" | ".4.205" => None,
        ".1.98" | ".5" => Some((EXPLICIT_LE, true)),
        s if [".4.", ".7.", ".8."].iter().any(|p| s.starts_with(p)) => Some((EXPLICIT_LE, true)),
        _ => None,
    }
}

/// VR of an element in an implicit VR data set.
fn implicit_vr(tag: Tag, signed_pixels: Option<bool>) -> Vr {
    // PS3.5 A.1 fixes these two to OW.
    if tag == PIXEL_DATA || (tag.group() & 0xFF00 == 0x6000 && tag.element() == 0x3000) {
        return Vr::Ow;
    }
    if tag.element() == 0x0000 {
        return Vr::Ul;
    }
    if tag.group() % 2 == 1 {
        // PS3.5 7.8.1: private creators are LO, the rest is unknown to us.
        let is_creator = (0x0010..=0x00FF).contains(&tag.element());
        return if is_creator { Vr::Lo } else { Vr::Un };
    }
    match StandardDataDictionary.by_tag(tag).map(|entry| entry.vr()) {
        Some(VirtualVr::Exact(vr)) => vr.into(),
        Some(VirtualVr::Xs) => match signed_pixels {
            Some(true) => Vr::Ss,
            Some(false) => Vr::Us,
            None => Vr::UsOrSs,
        },
        Some(VirtualVr::Ox | VirtualVr::Px) => Vr::ObOrOw,
        Some(VirtualVr::Lt) => Vr::UsOrOw,
        _ => Vr::Un,
    }
}
