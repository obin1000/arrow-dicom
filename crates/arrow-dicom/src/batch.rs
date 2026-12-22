use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

use arrow_array::builder::{
    LargeBinaryBuilder, LargeStringBuilder, ListBuilder, StringBuilder, StringDictionaryBuilder,
    UInt16Builder, UInt32Builder, UInt64Builder,
};
use arrow_array::types::Int32Type;
use arrow_array::{ArrayRef, RecordBatch};
use arrow_schema::{ArrowError, DataType, Field, Schema, SchemaRef};
use dicom_core::Tag;
use dicom_core::dictionary::{DataDictionary, DataDictionaryEntry};
use dicom_dictionary_std::StandardDataDictionary;

use crate::error::{Error, ParseError};
use crate::parse::{Element, Encoding, Event, PIXEL_DATA, Parser, SPECIFIC_CHARACTER_SET};
use crate::text::{self, Charset};
use crate::vr::Vr;

const FLOAT_PIXEL_DATA: Tag = Tag(0x7FE0, 0x0008);
const DOUBLE_FLOAT_PIXEL_DATA: Tag = Tag(0x7FE0, 0x0009);

/// Rows per batch. Bounds memory and keeps 32-bit string offsets from overflowing.
const MAX_BATCH_ROWS: usize = 65_536;

/// What to include when reading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadOptions {
    /// Copy pixel data into the `value` column. When false the pixel data row
    /// is still present, with its length, but `value` is null.
    pub include_pixel_data: bool,
    /// Accept files with a [`Deviation`](crate::Deviation) from the standard,
    /// and record it in the `deviations` column. When false they are refused.
    pub tolerant: bool,
}

impl ReadOptions {
    /// Set [`include_pixel_data`](Self::include_pixel_data).
    pub fn with_pixel_data(mut self, include: bool) -> Self {
        self.include_pixel_data = include;
        self
    }

    /// Set [`tolerant`](Self::tolerant).
    pub fn with_tolerant(mut self, tolerant: bool) -> Self {
        self.tolerant = tolerant;
        self
    }
}

/// Schema of every batch this library produces: one row per data element.
///
/// The columns are described in `docs/ARCHITECTURE.md`.
pub fn element_schema() -> SchemaRef {
    static SCHEMA: LazyLock<SchemaRef> = LazyLock::new(|| {
        let file = DataType::Dictionary(Box::new(DataType::Int32), Box::new(DataType::Utf8));
        Arc::new(Schema::new(vec![
            Field::new("file", file, false),
            Field::new("offset", DataType::UInt64, false),
            Field::new("path", DataType::Utf8, false),
            Field::new("depth", DataType::UInt16, false),
            Field::new("tag", DataType::UInt32, false),
            Field::new("vr", DataType::Utf8, false),
            Field::new("keyword", DataType::Utf8, true),
            Field::new("length", DataType::UInt32, true),
            Field::new("value", DataType::LargeBinary, true),
            Field::new("text", DataType::LargeUtf8, true),
            Field::new("text_status", DataType::Utf8, true),
            Field::new("deviations", DataType::List(deviation_field()), true),
        ]))
    });
    Arc::clone(&SCHEMA)
}

fn deviation_field() -> Arc<Field> {
    Arc::new(Field::new_list_field(DataType::Utf8, false))
}

/// Why the bytes of one file could not be turned into batches.
#[derive(Debug)]
pub(crate) enum BuildError {
    Parse(ParseError),
    Arrow(ArrowError),
}

impl From<ParseError> for BuildError {
    fn from(e: ParseError) -> Self {
        Self::Parse(e)
    }
}

impl From<ArrowError> for BuildError {
    fn from(e: ArrowError) -> Self {
        Self::Arrow(e)
    }
}

/// Read a complete DICOM file held in memory.
///
/// `name` fills the `file` column. No batches are returned unless the whole
/// file parsed successfully.
pub fn read_bytes(
    name: &str,
    data: &[u8],
    options: ReadOptions,
) -> Result<Vec<RecordBatch>, Error> {
    build(name, data, options).map_err(|e| match e {
        BuildError::Parse(source) => Error::Parse { path: name.into(), source },
        BuildError::Arrow(e) => Error::Arrow(e),
    })
}

/// One open sequence, and the state of the item being read inside it.
struct Level {
    /// Length of the path string up to and including the sequence's own tag.
    path_len: usize,
    items: u32,
    charset: Charset,
}

pub(crate) fn build(
    name: &str,
    data: &[u8],
    options: ReadOptions,
) -> Result<Vec<RecordBatch>, BuildError> {
    let mut batches = Vec::new();
    let mut rows = Rows::new();
    // Path of the enclosing item, such as `00081140[0].`, empty at top level.
    let mut prefix = String::new();
    let mut levels: Vec<Level> = Vec::new();
    let mut charset = Charset::default();
    let mut pixel_element = None;

    let parser = if options.tolerant { Parser::tolerant(data) } else { Parser::new(data) }?;
    for event in parser {
        match event? {
            Event::Element(element) => {
                let value = element.value.unwrap_or_default();
                if element.tag == SPECIFIC_CHARACTER_SET {
                    charset = Charset::from_value(value);
                }
                let is_pixels =
                    matches!(element.tag, PIXEL_DATA | FLOAT_PIXEL_DATA | DOUBLE_FLOAT_PIXEL_DATA);
                let value = (options.include_pixel_data || !is_pixels).then_some(value);
                rows.push(&prefix, levels.len(), &element, value, charset)?;
            }
            Event::SequenceStart(element) => {
                rows.push(&prefix, levels.len(), &element, None, charset)?;
                write_tag(&mut prefix, element.tag);
                levels.push(Level { path_len: prefix.len(), items: 0, charset });
            }
            Event::ItemStart => {
                if let Some(level) = levels.last_mut() {
                    prefix.truncate(level.path_len);
                    let _ = write!(prefix, "[{}].", level.items);
                    level.items = level.items.saturating_add(1);
                    // Items inherit the character set of the enclosing data set.
                    charset = level.charset;
                }
            }
            Event::ItemEnd => {}
            Event::FragmentsStart(element) => {
                rows.push(&prefix, levels.len(), &element, None, charset)?;
                write_tag(&mut prefix, element.tag);
                levels.push(Level { path_len: prefix.len(), items: 0, charset });
                pixel_element = Some(element);
            }
            Event::Fragment { offset, value, deviations } => {
                if let (Some(level), Some(element)) = (levels.last_mut(), pixel_element) {
                    let index = level.items;
                    level.items = level.items.saturating_add(1);
                    // A deviation needs a row to be recorded on.
                    if options.include_pixel_data || !deviations.is_empty() {
                        let path = format!("{prefix}[{index}]");
                        let length = u32::try_from(value.len()).ok();
                        let value = options.include_pixel_data.then_some(value);
                        let fragment = Element { offset, length, value, deviations, ..element };
                        rows.push_at(&path, levels.len(), &fragment, value, charset)?;
                    }
                }
            }
            Event::SequenceEnd => {
                if let Some(level) = levels.pop() {
                    // Drop the eight hex digits of the sequence's own tag.
                    prefix.truncate(level.path_len.saturating_sub(8));
                    charset = level.charset;
                }
            }
        }
        if rows.len >= MAX_BATCH_ROWS {
            batches.push(rows.finish(name)?);
        }
    }
    if rows.len > 0 {
        batches.push(rows.finish(name)?);
    }
    Ok(batches)
}

struct Rows {
    len: usize,
    offset: UInt64Builder,
    path: StringBuilder,
    depth: UInt16Builder,
    tag: UInt32Builder,
    vr: StringBuilder,
    keyword: StringBuilder,
    length: UInt32Builder,
    value: LargeBinaryBuilder,
    text: LargeStringBuilder,
    text_status: StringBuilder,
    deviations: ListBuilder<StringBuilder>,
}

impl Rows {
    fn new() -> Self {
        Self {
            len: 0,
            offset: UInt64Builder::new(),
            path: StringBuilder::new(),
            depth: UInt16Builder::new(),
            tag: UInt32Builder::new(),
            vr: StringBuilder::new(),
            keyword: StringBuilder::new(),
            length: UInt32Builder::new(),
            value: LargeBinaryBuilder::new(),
            text: LargeStringBuilder::new(),
            text_status: StringBuilder::new(),
            deviations: ListBuilder::new(StringBuilder::new()).with_field(deviation_field()),
        }
    }

    fn push(
        &mut self,
        prefix: &str,
        depth: usize,
        element: &Element<'_>,
        value: Option<&[u8]>,
        charset: Charset,
    ) -> Result<(), ArrowError> {
        let mut path = String::with_capacity(prefix.len().saturating_add(8));
        path.push_str(prefix);
        write_tag(&mut path, element.tag);
        self.push_at(&path, depth, element, value, charset)
    }

    fn push_at(
        &mut self,
        path: &str,
        depth: usize,
        element: &Element<'_>,
        value: Option<&[u8]>,
        charset: Charset,
    ) -> Result<(), ArrowError> {
        let Tag(group, number) = element.tag;
        self.offset.append_value(element.offset);
        self.path.append_value(path);
        self.depth.append_value(
            u16::try_from(depth).map_err(|e| ArrowError::ComputeError(e.to_string()))?,
        );
        self.tag.append_value((u32::from(group) << 16) | u32::from(number));
        self.vr.append_value(element.vr.as_str());
        self.keyword.append_option(keyword(element.tag));
        self.length.append_option(element.length);
        match value {
            Some(value) => match swapped(element.vr, value, element.encoding) {
                Some(value) => self.value.append_value(value),
                None => self.value.append_value(value),
            },
            None => self.value.append_null(),
        }
        match value.and_then(|value| text::decode(element.vr, value, charset)) {
            Some((text, status)) => {
                self.text.append_option(text);
                self.text_status.append_value(status.as_str());
            }
            None => {
                self.text.append_null();
                self.text_status.append_null();
            }
        }
        for deviation in element.deviations.iter() {
            self.deviations.values().append_value(deviation.as_str());
        }
        self.deviations.append(!element.deviations.is_empty());
        self.len = self.len.saturating_add(1);
        Ok(())
    }

    fn finish(&mut self, name: &str) -> Result<RecordBatch, ArrowError> {
        let mut file = StringDictionaryBuilder::<Int32Type>::new();
        file.append_n(name, self.len)?;
        self.len = 0;
        let columns: Vec<ArrayRef> = vec![
            Arc::new(file.finish()),
            Arc::new(self.offset.finish()),
            Arc::new(self.path.finish()),
            Arc::new(self.depth.finish()),
            Arc::new(self.tag.finish()),
            Arc::new(self.vr.finish()),
            Arc::new(self.keyword.finish()),
            Arc::new(self.length.finish()),
            Arc::new(self.value.finish()),
            Arc::new(self.text.finish()),
            Arc::new(self.text_status.finish()),
            Arc::new(self.deviations.finish()),
        ];
        RecordBatch::try_new(element_schema(), columns)
    }
}

fn write_tag(out: &mut String, tag: Tag) {
    let _ = write!(out, "{:04X}{:04X}", tag.group(), tag.element());
}

fn keyword(tag: Tag) -> Option<&'static str> {
    if tag.group() % 2 == 1 {
        return None;
    }
    // `by_tag` borrows from the (zero-sized) dictionary value, so give it a static one.
    static DICTIONARY: StandardDataDictionary = StandardDataDictionary;
    DICTIONARY.by_tag(tag).map(|entry| entry.alias())
}

/// Convert a big endian value to little endian, or `None` if already right.
fn swapped(vr: Vr, value: &[u8], encoding: Encoding) -> Option<Vec<u8>> {
    let word = vr.word_size();
    if !encoding.big_endian || word == 1 {
        return None;
    }
    let mut value = value.to_vec();
    // The parser has already checked that the length is a multiple of `word`.
    value.chunks_exact_mut(word).for_each(<[u8]>::reverse);
    Some(value)
}
