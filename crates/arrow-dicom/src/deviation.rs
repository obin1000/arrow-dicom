/// A departure from the standard that tolerant reading accepts and records.
///
/// Each of these leaves one way to read the file. Damage that would require a
/// guess, such as truncation, is refused in tolerant mode too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Deviation {
    /// The value has an odd length. It is kept exactly as declared.
    OddLength,
    /// The same tag occurred earlier in this data set. Both are kept.
    DuplicateTag,
    /// A higher tag occurred earlier in this data set.
    TagOrder,
    /// The 128 byte preamble and `DICM` marker are missing.
    MissingPreamble,
    /// There is no file meta group.
    MissingFileMeta,
    /// The file meta group does not start with its group length.
    MissingMetaGroupLength,
    /// The declared meta group length does not match the group 0002 elements.
    WrongMetaGroupLength,
    /// There is no transfer syntax UID. The encoding used is the only one in
    /// which the whole data set can be read.
    MissingTransferSyntax,
}

impl Deviation {
    const ALL: [Self; 8] = [
        Self::MissingPreamble,
        Self::MissingFileMeta,
        Self::MissingMetaGroupLength,
        Self::WrongMetaGroupLength,
        Self::MissingTransferSyntax,
        Self::DuplicateTag,
        Self::TagOrder,
        Self::OddLength,
    ];

    /// Value used in the `deviations` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OddLength => "odd_length",
            Self::DuplicateTag => "duplicate_tag",
            Self::TagOrder => "tag_order",
            Self::MissingPreamble => "missing_preamble",
            Self::MissingFileMeta => "missing_file_meta",
            Self::MissingMetaGroupLength => "missing_meta_group_length",
            Self::WrongMetaGroupLength => "wrong_meta_group_length",
            Self::MissingTransferSyntax => "missing_transfer_syntax",
        }
    }

    /// Whether this is about the file as a whole rather than one element.
    pub fn concerns_file(self) -> bool {
        !matches!(self, Self::OddLength | Self::DuplicateTag | Self::TagOrder)
    }

    fn bit(self) -> u8 {
        match self {
            Self::OddLength => 1,
            Self::DuplicateTag => 1 << 1,
            Self::TagOrder => 1 << 2,
            Self::MissingPreamble => 1 << 3,
            Self::MissingFileMeta => 1 << 4,
            Self::MissingMetaGroupLength => 1 << 5,
            Self::WrongMetaGroupLength => 1 << 6,
            Self::MissingTransferSyntax => 1 << 7,
        }
    }
}

/// Set of [`Deviation`]s found at one element. Always empty in strict mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Deviations(u8);

impl Deviations {
    /// Whether nothing deviated.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether `deviation` is in this set.
    pub fn contains(self, deviation: Deviation) -> bool {
        self.0 & deviation.bit() != 0
    }

    /// The deviations in this set.
    pub fn iter(self) -> impl Iterator<Item = Deviation> {
        Deviation::ALL.into_iter().filter(move |d| self.0 & d.bit() != 0)
    }

    pub(crate) fn insert(&mut self, deviation: Deviation) {
        self.0 |= deviation.bit();
    }
}
