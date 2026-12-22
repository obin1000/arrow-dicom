//! DICOM reader that produces Apache Arrow record batches.
//!
//! There are two views of a file. [`ElementReader`] gives every data element a row,
//! with the bytes of its value. [`AttributeReader`] gives every file a row, with a
//! typed column for each requested attribute.
//!
//! Anything the reader cannot interpret with certainty is reported, either as
//! an error for the file or as a status on the row. It is never guessed.
//!
//! Reading is strict by default. [`ReadOptions::with_tolerant`] accepts a fixed
//! set of [`Deviation`]s from the standard and records each one on its row.
//!
//! See `docs/ARCHITECTURE.md` for the schema and the reasoning behind it.
#![forbid(unsafe_code)]

mod attributes;
mod batch;
mod deviation;
mod error;
mod multiplicity;
pub mod parse;
mod stream;
pub mod text;
pub mod value;
mod vr;

pub use attributes::{AttributeOptions, AttributeReader, Column, ColumnError, ColumnErrorReason};
pub use batch::{ReadOptions, element_schema, read_bytes};
pub use deviation::{Deviation, Deviations};
pub use error::{Error, ParseError, ParseErrorKind};
pub use stream::{ElementReader, read_file};
pub use vr::Vr;

/// Compiles the Rust examples in the README.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
