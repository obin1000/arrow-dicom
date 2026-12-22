# Architecture

```
file bytes ──> parse::Parser ──┬──> batch ───────────────> ElementReader ────┬──> Arrow C stream ──> C, C++, Python, ...
               zero-copy events│    a row per element                        │
                               └──> value ──> attributes ─> AttributeReader ─┘
                                    exact conversion   a row per file
```

There are two tables. The **element table** is the complete record of a file. The
**attribute table** has one row per file and a typed column per requested attribute. It is
built from the parser's events, not from the element table.

New languages should bind to the Arrow C streams returned by
`arrow_dicom_read_elements` and `arrow_dicom_read_attributes`. Most Arrow implementations can import it directly, so
a binding does not need code for individual columns.

## Element table

One row per data element, in file order, including the file meta group. The
schema is the same for every file, so any set of files can be concatenated.

| Column | Type | Meaning |
|---|---|---|
| `file` | dictionary of string | Path as given |
| `offset` | uint64 | Position of the element's tag in the file |
| `path` | string | Location, such as `00081140[0].00081155`. Unique within a file, except for elements marked `duplicate_tag` |
| `depth` | uint16 | Number of enclosing sequences |
| `tag` | uint32 | `0xGGGGEEEE` |
| `vr` | string | Value representation. In implicit VR files it may be `US or SS`, `OB or OW` or `US or OW` when the file does not settle which |
| `keyword` | string, nullable | Dictionary keyword. Null for private and unknown tags |
| `length` | uint32, nullable | Declared length. Null if undefined |
| `value` | large binary, nullable | Stored bytes, with numbers converted to little endian. Null for sequences, encapsulated pixel data, and pixel data that was not requested |
| `text` | large string, nullable | Decoded text without trailing padding. Multiple values stay separated by `\` |
| `text_status` | string, nullable | `ok`, `invalid_bytes` or `unsupported_charset`. Null if not text |
| `deviations` | list of string, nullable | Departures from the standard that were accepted here, see [Tolerant mode](#tolerant-mode). Null if there are none, and so always null in strict mode |

When pixel data is requested, each encapsulated fragment is a row with path
`7FE00010[n]`. Fragment 0 is the Basic Offset Table.

## Attribute table

One row per file, in the order given.

| Column | Type | Meaning |
|---|---|---|
| `file` | string | Path as given |
| One per request | See below, nullable | The value, converted exactly. Null if absent, empty, or listed in `issues` |
| `issues` | list of struct of `column` and `reason`, nullable | What could not be converted, or is not as the standard says. `column` is null if it concerns the file as a whole |
| `error` | string, nullable | Why the file was refused. Only used if errors are reported rather than raised |

**The columns depend on the request, never on the files.** Their types follow from the
value representation (VR) in the dictionary:

| VR | Arrow type | Notes |
|---|---|---|
| `AE AS CS DT LO LT PN SH ST UC UI UR UT` | large string | Without trailing padding. `DT` is not converted, because values with and without a time zone do not fit one type |
| `US`, `UL`, `UV` | uint16, uint32, uint64 | |
| `SS`, `SL`, `SV` | int16, int32, int64 | |
| `US or SS` | int32 | Holds both |
| `FL`, `FD` | float32, float64 | |
| `IS` | int32 | The range that the standard allows |
| `DS` | float64 | Exact up to 15 digits. The standard allows 16 characters, and a number of 16 digits may be rounded. The stored text is in the element table |
| `DA` | date32 | Also in the old form `YYYY.MM.DD` |
| `TM` | time64, microseconds | Also in the old form `HH:MM:SS` |
| `AT` | uint32 | `0xGGGGEEEE` |
| Other | large binary | Numbers in little endian. Never split into several values |

An attribute that always has one value gives a single value. Every other gives a list, also
in files where it has one. An empty component, as in `0.5\`, is null in the list, or an empty
string in text. Attributes that stand for a range of tags, such as those of overlays, private
attributes and pixel data cannot be requested.

| `reason` | Meaning |
|---|---|
| `invalid_value` | Not a valid number, date or time |
| `partial_value` | A time without minutes or seconds |
| `out_of_range` | Valid, but does not fit the type. Includes leap seconds |
| `wrong_multiplicity` | More or fewer values than the dictionary allows |
| `unexpected_vr` | Stored with a VR that cannot be converted exactly, including `UN`. Integers may be stored in any integer VR in which they fit the type |
| `ambiguous_vr` | The file does not settle whether a number is signed |
| `invalid_bytes`, `unsupported_charset` | As `text_status` in the element table |
| `duplicate_tag` | In tolerant mode: the attribute, or a sequence around it, occurs more than once. There is no value |
| Other [deviations](#tolerant-mode) | In tolerant mode: accepted in this file or this attribute. The value is there |

An empty attribute is not an issue: the standard allows it, and it is common. The whole file is
parsed even if the requested attributes come first, because only that shows that it is intact.

## Tolerant mode

Strict mode is the default. Tolerant mode has to be asked for, and accepts these
deviations. A file that strict mode reads gives identical output.

| In `deviations` | Meaning | How it is read |
|---|---|---|
| `odd_length` | Value or fragment of odd length | Exactly the declared bytes |
| `duplicate_tag` | Tag that occurred earlier in the same data set | Both rows are kept. The later one is marked |
| `tag_order` | A higher tag occurred earlier in the same data set | Rows stay in file order |
| `missing_preamble` | No preamble and `DICM` marker | From the first byte, which must start a file meta group or group 0008 |
| `missing_file_meta` | No file meta group | As `missing_transfer_syntax` |
| `missing_meta_group_length` | (0002,0000) is not the first meta element | The meta group ends at the first other group |
| `wrong_meta_group_length` | (0002,0000) does not match the meta group | As above |
| `missing_transfer_syntax` | No (0002,0010) | In the one uncompressed encoding that fits, see below |

The last five concern the file as a whole and are recorded on its first row. A
fragment with an odd length gets a row even when pixel data was not requested.

The rule for what belongs in this list is that there must be one way to read the
file. That leads to these limits:

- **Truncated files are refused.** So is a meta group length that points past
  the end of the file, because that may be truncation too.
- **Numbers of the wrong size are refused**, such as a `US` of 3 bytes. `OW` may
  be odd in little endian, where its bytes can be kept as they are.
- **Elements that control how others are read must be unique and in order**:
  Transfer Syntax UID, Specific Character Set and Pixel Representation.
- **In implicit VR, a misplaced tag must be in the dictionary.** An unknown one
  cannot be told from a parser that has lost its place, for instance because a
  writer padded a value without counting the padding.
- **Without a transfer syntax, the whole data set is read in each of the three
  uncompressed encodings, and exactly one must succeed.** The data set must
  start with group 0008. Encapsulated pixel data is refused, because its codec
  would remain unknown.

What to do with a recorded deviation is up to the caller. In particular, choosing
between duplicates needs a decision: they may hold different values. The attribute table
therefore gives no value for them.

## Decisions

**Two tables.** A DICOM file is a tree. One row per element loses nothing of it, but mixes
all types in one column. One row per file is what analysis needs, but only works for
attributes that the caller chooses: a schema that depends on the files would not be stable.

**All or nothing per file.** A file that cannot be accepted produces an error
with a byte offset, and no rows. This holds in both modes. An error ends the stream. Skipping a
file silently is not possible.

**Doubt is visible.** Text that cannot be decoded exactly has a null `text`, a
reason in `text_status`, and its bytes in `value`. Ambiguous VRs say so.

**Our own parser.** The first plan was to build on the `dicom-parser` crate
from dicom-rs (0.10.1). Reading its source showed behaviour that is reasonable
for a general toolkit but conflicts with the rules above:

- The end of the file is accepted wherever a tag is expected, even inside an
  open sequence, and likewise inside encapsulated pixel data.
- `UN` elements of undefined length are read with the encoding of the
  surrounding data, not as implicit VR little endian (PS3.5 6.2.2).
- Unknown VR codes are treated as `UN`.
- An unsupported character set is logged and otherwise ignored.
- In raw mode, signed `US or SS` attributes are reported as `US`.

Our parser is a few hundred lines, borrows from the input, does not recurse and
contains no `unsafe`. The data dictionary still comes from dicom-rs.

**Files are read into memory, not mapped.** If another process truncates a
mapped file, the reading process can crash.

**Error messages contain no element values**, so they can be logged. They do
contain file paths.

## How correctness is checked

- Tests build files byte by byte and check values, offsets and errors.
- One test cuts a file at every byte. Each cut must be detected, except between
  two top-level elements, where DICOM gives no means to detect it.
- Every element of the files bundled with pydicom is compared with pydicom.
  Files that are refused are listed, each with its expected reason. Those that
  tolerant mode accepts are compared too, along with what it must record.
- The headers are cut off those same files, and tolerant mode must find the
  right encoding for each or refuse it.
- Every standard attribute in those files is also requested from the attribute table, about
  12,900 in total. Each value must equal pydicom's, and the number of values that are not
  converted is listed per file and reason.
- The number of values that each attribute may have is compared with pydicom's dictionary.
- Property tests and a fuzz target feed in random and damaged input.
- Lints forbid panics, unchecked arithmetic, indexing and narrowing casts in
  library code.

## Known limits

- Deflated transfer syntaxes are refused.
- Text is decoded for ASCII, ISO_IR 100 (Latin-1) and ISO_IR 192 (UTF-8). For
  other character sets only plain ASCII values are decoded.
- Unknown VR codes and files encoded differently from their transfer syntax are
  refused, also in tolerant mode. Both occur in practice.
- A file cut off between two top-level elements reads as a shorter file.
  Callers should check that the elements they need are present.
- A file is held in memory in full, and pixel data bytes are read even when
  they are not requested.

## Next steps

1. More character sets, each checked against the examples in PS3.5.
2. In the attribute table: all items of a sequence as a list, and private attributes.
3. Pixel data as Arrow tensors: native first, then compressed formats.
4. Reading files in parallel, and skipping pixel data on disk.
