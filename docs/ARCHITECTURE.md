# Architecture

```
file bytes ──> parse::Parser ──> batch ──> ElementReader ──> Arrow C stream ──> C, C++, Python, ...
               zero-copy events  columns   one file at a time
```

New languages should bind to the Arrow C stream returned by
`arrow_dicom_read_files`. Most Arrow implementations can import it directly, so
a binding does not need code for individual columns.

## Schema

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
between duplicates needs a decision: they may hold different values.

## Decisions

**Elements as rows, not files as rows.** A table with one column per attribute
needs a schema that depends on the files, and has to resolve conflicts between
them. That belongs in a layer on top, where the caller chooses the columns.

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
- Property tests and a fuzz target feed in random and damaged input.
- Lints forbid panics, unchecked arithmetic, indexing and narrowing casts in
  library code.

## Known limits

[CONFORMANCE.md](CONFORMANCE.md) lists what is supported per part of the standard.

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

1. Typed columns for numbers, dates and times, with a status like `text_status`.
2. A wide table: one row per file, for attributes chosen by the caller.
3. More character sets, each checked against the examples in PS3.5.
4. Pixel data as Arrow tensors: native first, then compressed formats.
5. Reading files in parallel, and skipping pixel data on disk.
