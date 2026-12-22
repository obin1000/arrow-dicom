use std::path::PathBuf;

use dicom_core::Tag;

/// Failure to read one DICOM file.
///
/// Messages name tags and byte offsets but never element values, so logging an
/// error does not leak patient data. File paths are included.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file could not be read from storage.
    #[error("{}: {source}", path.display())]
    Io {
        /// File being read.
        path: PathBuf,
        /// Underlying failure.
        source: std::io::Error,
    },
    /// The file was read but is not DICOM that this library can interpret.
    #[error("{}: {source}", path.display())]
    Parse {
        /// File being read.
        path: PathBuf,
        /// Underlying failure.
        source: ParseError,
    },
    /// A record batch could not be assembled.
    #[error("could not build record batch: {0}")]
    Arrow(#[from] arrow_schema::ArrowError),
}

/// Why a byte sequence was rejected, and where.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("at byte {offset}: {kind}")]
pub struct ParseError {
    /// Offset from the start of the file.
    pub offset: u64,
    /// What was wrong.
    pub kind: ParseErrorKind,
}

/// The ways in which a file can be rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ParseErrorKind {
    /// The `DICM` marker is missing.
    #[error("not a DICOM file: no DICM marker after the 128 byte preamble")]
    NotDicom,
    /// File meta information does not start with its group length.
    #[error("file meta information must start with its group length (0002,0000)")]
    MissingMetaGroupLength,
    /// The declared meta group length does not match the group 0002 elements.
    #[error("file meta group length does not match the group 0002 elements")]
    WrongMetaGroupLength,
    /// No Transfer Syntax UID.
    #[error("file meta information has no transfer syntax UID (0002,0010)")]
    MissingTransferSyntax,
    /// Tolerant mode only: no transfer syntax, and the encoding is not evident.
    #[error("no transfer syntax UID, and not exactly one encoding fits the whole data set")]
    UndeterminedEncoding,
    /// The transfer syntax is unknown, or needs decompression first.
    #[error("transfer syntax {0:?} is not supported")]
    UnsupportedTransferSyntax(String),
    /// Data ended, or a parent ended, before this structure did.
    #[error("truncated: {needed} bytes needed but only {available} available")]
    Truncated {
        /// Bytes the structure declares.
        needed: u64,
        /// Bytes left in the enclosing structure.
        available: u64,
    },
    /// An undefined length sequence or item was never closed.
    #[error("undefined length sequence or item has no delimiter")]
    MissingDelimiter,
    /// An item or delimiter tag appeared where it is not allowed.
    #[error("unexpected tag {0}")]
    UnexpectedTag(Tag),
    /// The two VR bytes are not a known value representation.
    #[error("element {0} has an unknown value representation")]
    UnknownVr(Tag),
    /// Undefined length on an element that cannot have it.
    #[error("element {0} may not have undefined length")]
    UndefinedLength(Tag),
    /// Length is odd, or not a multiple of the VR's word size.
    #[error("element {tag} has invalid length {length}")]
    InvalidLength {
        /// Element with the bad length.
        tag: Tag,
        /// Declared length.
        length: u32,
    },
    /// Tags within a data set must strictly increase.
    #[error("element {0} is duplicated or out of order")]
    TagOrder(Tag),
    /// Sequences are nested deeper than the reader accepts.
    #[error("sequences are nested too deeply")]
    TooDeep,
}
