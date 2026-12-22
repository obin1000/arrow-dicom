//! One row per file, with a typed column per requested attribute.

use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow_array::builder::{
    LargeBinaryBuilder, LargeStringBuilder, ListBuilder, StringBuilder, StructBuilder,
};
use arrow_array::types::{
    ArrowPrimitiveType, Date32Type, Float32Type, Float64Type, Int16Type, Int32Type, Int64Type,
    Time64MicrosecondType, UInt16Type, UInt32Type, UInt64Type,
};
use arrow_array::{ArrayRef, ListArray, PrimitiveArray, RecordBatch, RecordBatchReader};
use arrow_schema::{ArrowError, DataType, Field, Fields, Schema, SchemaRef, TimeUnit};
use dicom_core::Tag;
use dicom_core::dictionary::{DataDictionary, DataDictionaryEntry, TagRange, VirtualVr};
use dicom_dictionary_std::StandardDataDictionary;

use crate::deviation::{Deviation, Deviations};
use crate::error::{Error, ParseError};
use crate::parse::{Element, Event, PIXEL_DATA, Parser, SPECIFIC_CHARACTER_SET};
use crate::stream::load;
use crate::text::Charset;
use crate::value::{Attribute, Issue, ValueType, Values};

/// Rows per batch, unless their values get large first.
const MAX_BATCH_ROWS: usize = 1024;
const MAX_BATCH_BYTES: usize = 64 << 20;

const FILE: &str = "file";
const ISSUES: &str = "issues";
const ERROR: &str = "error";

/// A requested attribute that cannot become a column.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("column {request:?}: {reason}")]
pub struct ColumnError {
    /// The request, or the name of the column.
    pub request: String,
    /// What is wrong with it.
    pub reason: ColumnErrorReason,
}

/// The ways in which a request can be wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ColumnErrorReason {
    /// Neither a keyword nor a tag of a standard attribute.
    #[error("not a keyword or tag in the DICOM dictionary")]
    Unknown,
    /// Stands for a range of tags, such as those of overlays.
    #[error("attributes that repeat over several groups are not supported")]
    Repeating,
    /// A sequence on the way to the attribute has no valid item number.
    #[error(
        "a sequence needs an item number, as in ReferencedImageSequence[0].FrameOfReferenceUID"
    )]
    MissingItem,
    /// An item number on something that is not a sequence.
    #[error("only a sequence can have an item number")]
    NotASequence,
    /// A sequence has no value of its own.
    #[error("a sequence is not a value, request an attribute inside it")]
    IsSequence,
    /// Pixel data does not belong in this table.
    #[error("pixel data is not available as a column")]
    PixelData,
    /// Two columns have the same name.
    #[error("the name is used more than once, or for a column that is always present")]
    DuplicateName,
}

/// A requested attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    name: String,
    /// Sequences around the attribute, each with an item number.
    sequences: Vec<(Tag, u32)>,
    attribute: Attribute,
}

impl Column {
    /// Request an attribute by keyword, such as `PatientID`, or by tag, such as
    /// `00100020`. Inside a sequence, the item is explicit:
    /// `ReferencedImageSequence[0].ReferencedSOPInstanceUID`.
    pub fn new(request: &str) -> Result<Self, ColumnError> {
        let fail = |reason| Err(ColumnError { request: request.to_owned(), reason });
        let mut parts: Vec<&str> = request.split('.').collect();
        let last = parts.pop().unwrap_or_default();

        let mut sequences = Vec::with_capacity(parts.len());
        for part in parts {
            let (name, item) = match part.strip_suffix(']').and_then(|p| p.split_once('[')) {
                Some((name, item)) if item.bytes().all(|b| b.is_ascii_digit()) => (name, item),
                _ => return fail(ColumnErrorReason::MissingItem),
            };
            let Ok(item) = item.parse() else {
                return fail(ColumnErrorReason::MissingItem);
            };
            match look_up(name) {
                Ok((tag, true)) => sequences.push((tag, item)),
                Ok((_, false)) => return fail(ColumnErrorReason::NotASequence),
                Err(reason) => return fail(reason),
            }
        }

        if last.contains('[') {
            let name = last.split('[').next().unwrap_or_default();
            return fail(match look_up(name) {
                Ok((_, true)) => ColumnErrorReason::IsSequence,
                Ok((_, false)) => ColumnErrorReason::NotASequence,
                Err(reason) => reason,
            });
        }
        let tag = match look_up(last) {
            Ok((_, true)) => return fail(ColumnErrorReason::IsSequence),
            Ok((PIXEL_DATA | Tag(0x7FE0, 0x0008 | 0x0009), _)) => {
                return fail(ColumnErrorReason::PixelData);
            }
            Ok((tag, false)) => tag,
            Err(reason) => return fail(reason),
        };
        match Attribute::from_tag(tag) {
            Some(attribute) => Ok(Self { name: request.to_owned(), sequences, attribute }),
            None => fail(ColumnErrorReason::Unknown),
        }
    }

    /// Give the column another name than the request.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    fn field(&self) -> Field {
        let value_type = match self.attribute.value_type {
            ValueType::Text => DataType::LargeUtf8,
            ValueType::UInt16 => DataType::UInt16,
            ValueType::UInt32 | ValueType::Tag => DataType::UInt32,
            ValueType::UInt64 => DataType::UInt64,
            ValueType::Int16 => DataType::Int16,
            ValueType::Int32 => DataType::Int32,
            ValueType::Int64 => DataType::Int64,
            ValueType::Float32 => DataType::Float32,
            ValueType::Float64 => DataType::Float64,
            ValueType::Date => DataType::Date32,
            ValueType::Time => DataType::Time64(TimeUnit::Microsecond),
            ValueType::Binary => DataType::LargeBinary,
        };
        let data_type = if self.is_list() {
            DataType::List(Arc::new(Field::new_list_field(value_type, true)))
        } else {
            value_type
        };
        Field::new(&self.name, data_type, true)
    }

    fn is_list(&self) -> bool {
        !self.attribute.multiplicity.is_one()
    }
}

/// Find the tag of a keyword or tag, and whether it is a sequence.
fn look_up(request: &str) -> Result<(Tag, bool), ColumnErrorReason> {
    let is_tag = request.len() == 8 && request.bytes().all(|b| b.is_ascii_hexdigit());
    let entry = if is_tag {
        let number = u32::from_str_radix(request, 16).unwrap_or_default();
        let [g1, g0, e1, e0] = number.to_be_bytes();
        let tag = Tag(u16::from_be_bytes([g1, g0]), u16::from_be_bytes([e1, e0]));
        StandardDataDictionary.by_tag(tag)
    } else {
        StandardDataDictionary.by_name(request)
    };
    let entry = entry.ok_or(ColumnErrorReason::Unknown)?;
    let TagRange::Single(tag) = entry.tag_range() else {
        return Err(ColumnErrorReason::Repeating);
    };
    Ok((tag, entry.vr() == VirtualVr::Exact(dicom_core::VR::SQ)))
}

/// How to read attributes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AttributeOptions {
    /// Accept files with a [`Deviation`] from the standard. Those that concern the
    /// whole file or a requested attribute are listed in `issues`.
    pub tolerant: bool,
    /// Give a file that cannot be read a row with only `file` and `error`, and go
    /// on. When false, such a file ends the stream with an error.
    pub report_errors: bool,
}

impl AttributeOptions {
    /// Set [`tolerant`](Self::tolerant).
    pub fn with_tolerant(mut self, tolerant: bool) -> Self {
        self.tolerant = tolerant;
        self
    }

    /// Set [`report_errors`](Self::report_errors).
    pub fn with_report_errors(mut self, report: bool) -> Self {
        self.report_errors = report;
        self
    }
}

/// Stream of batches with one row per file, in the order given.
///
/// The columns are `file`, the requested attributes, `issues` and `error`. They
/// depend on the request only, never on the files. A null without an entry in
/// `issues` means that the attribute is absent or empty.
#[derive(Debug)]
pub struct AttributeReader {
    paths: std::vec::IntoIter<PathBuf>,
    request: Request,
    options: AttributeOptions,
    schema: SchemaRef,
    /// Reading stopped at this error. Rows before it are returned first.
    failed: Option<ArrowError>,
    done: bool,
}

impl AttributeReader {
    /// Nothing is opened until the first batch is requested.
    pub fn new(
        paths: impl IntoIterator<Item = PathBuf>,
        columns: Vec<Column>,
        options: AttributeOptions,
    ) -> Result<Self, ColumnError> {
        let mut names = HashSet::from([FILE, ISSUES, ERROR]);
        for column in &columns {
            if !names.insert(&column.name) {
                return Err(ColumnError {
                    request: column.name.clone(),
                    reason: ColumnErrorReason::DuplicateName,
                });
            }
        }
        let mut fields = vec![Field::new(FILE, DataType::Utf8, false)];
        fields.extend(columns.iter().map(Column::field));
        fields.push(Field::new(ISSUES, DataType::List(issue_field()), true));
        fields.push(Field::new(ERROR, DataType::Utf8, true));
        let paths = paths.into_iter().collect::<Vec<_>>().into_iter();
        Ok(Self {
            paths,
            request: Request::new(columns),
            options,
            schema: Arc::new(Schema::new(fields)),
            failed: None,
            done: false,
        })
    }

    fn read(&self, path: &Path) -> Result<Row, Error> {
        let data = load(path)?;
        self.request
            .read(&data, self.options.tolerant)
            .map_err(|source| Error::Parse { path: path.into(), source })
    }

    /// Read files until there are enough rows for a batch.
    fn next_rows(&mut self) -> Vec<(String, Result<Row, String>)> {
        let mut rows = Vec::new();
        let mut bytes = 0usize;
        while rows.len() < MAX_BATCH_ROWS && bytes < MAX_BATCH_BYTES {
            let Some(path) = self.paths.next() else {
                self.done = true;
                break;
            };
            // Panics must not cross the C stream interface: that aborts the host.
            let result = catch_unwind(AssertUnwindSafe(|| self.read(&path)));
            let (error, message) = match result {
                Ok(Ok(row)) => {
                    bytes = bytes.saturating_add(row.size());
                    rows.push((path.to_string_lossy().into_owned(), Ok(row)));
                    continue;
                }
                Ok(Err(error)) => {
                    // The path has a column of its own.
                    let message = match &error {
                        Error::Io { source, .. } => source.to_string(),
                        Error::Parse { source, .. } => source.to_string(),
                        Error::Arrow(source) => source.to_string(),
                    };
                    (ArrowError::ExternalError(Box::new(error)), message)
                }
                Err(_) => {
                    let message = "internal error".to_owned();
                    let full = format!("{}: {message}", path.display());
                    (ArrowError::ComputeError(full), message)
                }
            };
            if !self.options.report_errors {
                self.failed = Some(error);
                self.done = true;
                break;
            }
            rows.push((path.to_string_lossy().into_owned(), Err(message)));
        }
        rows
    }

    fn batch(&self, rows: Vec<(String, Result<Row, String>)>) -> Result<RecordBatch, ArrowError> {
        let mut file = StringBuilder::new();
        let mut error = StringBuilder::new();
        let fields = issue_fields();
        let mut issues =
            ListBuilder::new(StructBuilder::from_fields(fields, 0)).with_field(issue_field());
        let columns = &self.request.columns;
        let mut values: Vec<VecDeque<Option<Values>>> = vec![VecDeque::new(); columns.len()];

        for (path, result) in rows {
            file.append_value(path);
            let row = match result {
                Ok(row) => {
                    error.append_null();
                    row
                }
                Err(message) => {
                    error.append_value(message);
                    Row { values: vec![None; columns.len()], issues: Vec::new() }
                }
            };
            for (column, value) in values.iter_mut().zip(row.values) {
                column.push_back(value);
            }
            for (column, reason) in &row.issues {
                let name = column.and_then(|i| columns.get(i)).map(|c| c.name.as_str());
                let builder = issues.values();
                for (index, text) in [(0, name), (1, Some(*reason))] {
                    if let Some(field) = builder.field_builder::<StringBuilder>(index) {
                        field.append_option(text);
                    }
                }
                builder.append(true);
            }
            issues.append(!row.issues.is_empty());
        }

        let mut arrays: Vec<ArrayRef> = vec![Arc::new(file.finish())];
        arrays.extend(columns.iter().zip(values).map(|(column, values)| array(column, values)));
        arrays.push(Arc::new(issues.finish()));
        arrays.push(Arc::new(error.finish()));
        RecordBatch::try_new(Arc::clone(&self.schema), arrays)
    }
}

impl Iterator for AttributeReader {
    type Item = Result<RecordBatch, ArrowError>;

    fn next(&mut self) -> Option<Self::Item> {
        if !self.done {
            let rows = self.next_rows();
            if !rows.is_empty() {
                return Some(self.batch(rows));
            }
        }
        self.failed.take().map(Err)
    }
}

impl RecordBatchReader for AttributeReader {
    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }
}

fn issue_fields() -> Fields {
    Fields::from(vec![
        Field::new("column", DataType::Utf8, true),
        Field::new("reason", DataType::Utf8, false),
    ])
}

fn issue_field() -> Arc<Field> {
    Arc::new(Field::new_list_field(DataType::Struct(issue_fields()), false))
}

/// Values of one file, in the order of the columns.
struct Row {
    values: Vec<Option<Values>>,
    /// Column, or `None` for the file as a whole, and what is wrong.
    issues: Vec<(Option<usize>, &'static str)>,
}

impl Row {
    /// Bytes in values that can be large.
    fn size(&self) -> usize {
        let size = |values: &Option<Values>| match values {
            Some(Values::Text(v)) => v.iter().map(String::len).sum(),
            Some(Values::Binary(v)) => v.len(),
            _ => 0,
        };
        self.values.iter().map(size).fold(0, usize::saturating_add)
    }
}

/// What has been found for one column in the current file.
#[derive(Clone, Default)]
struct Cell {
    value: Option<Values>,
    issue: Option<Issue>,
    deviations: Deviations,
}

/// An open sequence or encapsulated pixel data.
struct Level {
    tag: Tag,
    /// Number of the current item. `None` before the first.
    item: Option<u32>,
    charset: Charset,
}

#[derive(Debug)]
struct Request {
    columns: Vec<Column>,
    /// Tags of all attributes and of the sequences around them.
    tags: HashSet<Tag>,
}

impl Request {
    fn new(columns: Vec<Column>) -> Self {
        let tags = columns
            .iter()
            .flat_map(|c| c.sequences.iter().map(|s| s.0).chain([c.attribute.tag]))
            .collect();
        Self { columns, tags }
    }

    /// Read a complete file. All of it is parsed, also after the last attribute,
    /// because only that shows whether the file is intact.
    fn read(&self, data: &[u8], tolerant: bool) -> Result<Row, ParseError> {
        let mut cells = vec![Cell::default(); self.columns.len()];
        let mut issues = Vec::new();
        let mut levels: Vec<Level> = Vec::new();
        let mut charset = Charset::default();

        let parser = if tolerant { Parser::tolerant(data) } else { Parser::new(data) }?;
        for event in parser {
            match event? {
                Event::Element(element) => {
                    if element.tag == SPECIFIC_CHARACTER_SET {
                        charset = Charset::from_value(element.value.unwrap_or_default());
                    }
                    self.visit(&element, &levels, charset, &mut cells, &mut issues);
                }
                Event::SequenceStart(element) | Event::FragmentsStart(element) => {
                    self.visit(&element, &levels, charset, &mut cells, &mut issues);
                    levels.push(Level { tag: element.tag, item: None, charset });
                }
                Event::ItemStart => {
                    if let Some(level) = levels.last_mut() {
                        level.item = Some(level.item.map_or(0, |n| n.saturating_add(1)));
                        // Items inherit the character set of the enclosing data set.
                        charset = level.charset;
                    }
                }
                Event::SequenceEnd => {
                    if let Some(level) = levels.pop() {
                        charset = level.charset;
                    }
                }
                Event::ItemEnd | Event::Fragment { .. } => {}
            }
        }

        let mut values = Vec::with_capacity(cells.len());
        for (index, cell) in cells.into_iter().enumerate() {
            // With two candidates there is no telling which is right.
            let duplicate = cell.deviations.contains(Deviation::DuplicateTag);
            if let Some(issue) = cell.issue.filter(|_| !duplicate) {
                issues.push((Some(index), issue.as_str()));
            }
            issues.extend(cell.deviations.iter().map(|d| (Some(index), d.as_str())));
            values.push(cell.value.filter(|_| !duplicate));
        }
        Ok(Row { values, issues })
    }

    /// Take from an element what the columns need.
    fn visit(
        &self,
        element: &Element<'_>,
        levels: &[Level],
        charset: Charset,
        cells: &mut [Cell],
        issues: &mut Vec<(Option<usize>, &'static str)>,
    ) {
        issues.extend(
            element.deviations.iter().filter(|d| d.concerns_file()).map(|d| (None, d.as_str())),
        );
        if !self.tags.contains(&element.tag) {
            return;
        }
        for (column, cell) in self.columns.iter().zip(cells) {
            let Some((around, inside)) = column.sequences.split_at_checked(levels.len()) else {
                continue;
            };
            let here = around.iter().zip(levels).all(|(s, l)| s.0 == l.tag && Some(s.1) == l.item);
            let wanted = inside.first().map_or(column.attribute.tag, |s| s.0);
            if !here || wanted != element.tag {
                continue;
            }
            for deviation in element.deviations.iter().filter(|d| !d.concerns_file()) {
                cell.deviations.insert(deviation);
            }
            if inside.is_empty() {
                match column.attribute.convert(element, charset) {
                    Ok(value) => cell.value = value,
                    Err(issue) => cell.issue = Some(issue),
                }
            } else if element.value.is_some_and(|value| !value.is_empty()) {
                // The attribute may be in here, but this is not stored as a sequence.
                cell.issue = Some(Issue::UnexpectedVr);
            }
        }
    }
}

/// Build the array of one column.
fn array(column: &Column, values: VecDeque<Option<Values>>) -> ArrayRef {
    /// Take the numbers out of the one variant that a column can have.
    macro_rules! numbers {
        ($variant:ident, $arrow:ty) => {
            primitive::<$arrow>(
                column.is_list(),
                values.into_iter().map(|values| match values {
                    Some(Values::$variant(numbers)) => Some(numbers),
                    _ => None,
                }),
            )
        };
    }
    match column.attribute.value_type {
        ValueType::Text => text(column.is_list(), values),
        ValueType::Binary => {
            let mut builder = LargeBinaryBuilder::new();
            for values in values {
                match values {
                    Some(Values::Binary(bytes)) => builder.append_value(bytes),
                    _ => builder.append_null(),
                }
            }
            Arc::new(builder.finish())
        }
        ValueType::UInt16 => numbers!(UInt16, UInt16Type),
        ValueType::UInt32 => numbers!(UInt32, UInt32Type),
        ValueType::UInt64 => numbers!(UInt64, UInt64Type),
        ValueType::Int16 => numbers!(Int16, Int16Type),
        ValueType::Int32 => numbers!(Int32, Int32Type),
        ValueType::Int64 => numbers!(Int64, Int64Type),
        ValueType::Float32 => numbers!(Float32, Float32Type),
        ValueType::Float64 => numbers!(Float64, Float64Type),
        ValueType::Tag => numbers!(Tag, UInt32Type),
        ValueType::Date => numbers!(Date, Date32Type),
        ValueType::Time => numbers!(Time, Time64MicrosecondType),
    }
}

fn primitive<T: ArrowPrimitiveType>(
    is_list: bool,
    rows: impl Iterator<Item = Option<Vec<Option<T::Native>>>>,
) -> ArrayRef {
    if is_list {
        let rows: Vec<_> = rows.collect();
        Arc::new(ListArray::from_iter_primitive::<T, _, _>(rows))
    } else {
        // The multiplicity has been checked, so there is exactly one.
        let array: PrimitiveArray<T> =
            rows.map(|row| row.and_then(|numbers| numbers.first().copied().flatten())).collect();
        Arc::new(array)
    }
}

fn text(is_list: bool, rows: VecDeque<Option<Values>>) -> ArrayRef {
    let rows = rows.into_iter().map(|values| match values {
        Some(Values::Text(texts)) => Some(texts),
        _ => None,
    });
    if is_list {
        let mut builder = ListBuilder::new(LargeStringBuilder::new());
        for row in rows {
            for text in row.iter().flatten() {
                builder.values().append_value(text);
            }
            builder.append(row.is_some());
        }
        Arc::new(builder.finish())
    } else {
        let mut builder = LargeStringBuilder::new();
        for row in rows {
            builder.append_option(row.and_then(|texts| texts.into_iter().next()));
        }
        Arc::new(builder.finish())
    }
}
