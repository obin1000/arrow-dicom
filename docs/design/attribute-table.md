# Design: a table with one row per file

Status: proposal, not built. Covers issues
[#5](https://github.com/obin1000/arrow-dicom/issues/5) (typed values) and
[#6](https://github.com/obin1000/arrow-dicom/issues/6) (one row per file).

## Why

A DICOM file is a tree, not a table. The current output flattens that tree into one
row per element. This loses nothing, but it is not columnar in a useful way: names,
dates and image sizes share one column of bytes, and every user has to filter, pivot
and convert.

Across many files, DICOM is columnar. Each attribute is a column with one type. This
design adds that table. The element table stays, as the complete record underneath.

## What it looks like

```py
import arrow_dicom
import pyarrow as pa

table = pa.table(arrow_dicom.read_attributes(
    ["ct.dcm", "mr.dcm", "greek.dcm"],
    ["PatientName", "Modality", "StudyDate", "Rows", "PixelSpacing"],
))
```

| file | PatientName | Modality | StudyDate | Rows | PixelSpacing | issues | error |
|---|---|---|---|---|---|---|---|
| ct.dcm | Doe^Jane | CT | 2004-01-19 | 128 | [0.66, 0.66] | *null* | *null* |
| mr.dcm | Roe^John | MR | 2004-08-26 | 64 | [0.31, 0.31] | *null* | *null* |
| greek.dcm | *null* | OT | *null* | *null* | *null* | [{PatientName, unsupported_charset}] | *null* |

## Rules

1. **The schema depends on the request, never on the files.** Column types come from
   the DICOM dictionary. The same request always gives the same schema, so results can
   be concatenated and written to one Parquet dataset.
2. **A value is exact, or it is null with a reason in `issues`.** Null without a reason
   means that the attribute is absent or empty.
3. **Nothing is chosen on the user's behalf.** Two values where one is allowed is an
   issue, not a reason to take the first.
4. **The whole file is still parsed**, so a truncated file is noticed even if the
   requested attributes come before the damage.

## Requesting columns

| Request | Meaning |
|---|---|
| `"PatientID"` | Top-level attribute, by keyword |
| `"00100020"` | The same, by tag |
| `"ReferencedImageSequence[0].ReferencedSOPInstanceUID"` | Inside a sequence, with an explicit item |
| `{"id": "PatientID"}` | A dictionary instead of a list, to choose column names |

A request that cannot work is an error before any file is opened: an unknown keyword, a
sequence without an item number, the same column twice, or pixel data.

## Types

| Value representation | Arrow type | Notes |
|---|---|---|
| `AE AS CS LO LT PN SH ST UC UI UR UT` | large string | As `text` in the element table |
| `US`, `UL`, `UV` | uint16, uint32, uint64 | |
| `SS`, `SL`, `SV` | int16, int32, int64 | |
| `US or SS` | int32 | Holds both. Null with `ambiguous_vr` if the file does not settle the sign |
| `FL`, `FD` | float32, float64 | |
| `AT` | uint32 | `0xGGGGEEEE` |
| `IS` | int32 | The range the standard allows |
| `DS` | float64 | See below |
| `DA` | date32 | Also accepts the old form `YYYY.MM.DD` |
| `TM` | time64, microseconds | Also accepts the old form `HH:MM:SS`. `1430` gives `partial_value`: no seconds are made up |
| `DT` | large string | Stays text for now. Values with and without a time zone do not fit one timestamp type |
| Other binary | large binary | |

**Several values.** The dictionary says how many values an attribute has. If that is
always one, the column holds single values. Otherwise it holds lists, also for files with
only one value. A count that the dictionary does not allow gives `wrong_multiplicity`.

**Decimal strings (`DS`).** They hold up to 16 characters, and float64 is exact to 15
digits. In a test with random values, no number of 15 digits lost anything, and about 5%
of those with 16 digits did. None of the 1498 `DS` values in pydicom's sample files did.
Float64 is what analysis tools expect and what pydicom uses by default. The original text
stays available in the element table.

## Problems

`issues` is a list of `{column, reason}`:

| Reason | Meaning |
|---|---|
| `invalid_value` | Not a valid number, date or time |
| `partial_value` | A time without minutes or seconds |
| `out_of_range` | Does not fit the type that the standard prescribes |
| `wrong_multiplicity` | More or fewer values than allowed |
| `unexpected_vr` | Stored with a type that cannot be converted exactly, including `UN` |
| `ambiguous_vr` | The file does not say which of two types applies |
| `invalid_bytes`, `unsupported_charset` | As `text_status` in the element table |
| `duplicate_tag` | Tolerant mode: occurs more than once |

In tolerant mode, other deviations of a requested attribute are listed too, but keep their
value. Deviations of the file as a whole have a null `column`.

Empty attributes are not issues. The standard allows them, and they are common: 817 in the
179 sample files that are accepted. Listing them would hide the real problems.

**Files that are refused.** By default the stream ends with an error, as it does now. With
`errors="report"`, a refused file gets a row with only `file` and `error` filled in, and
reading continues. For a large archive this is the practical way to find the bad files. No
file is ever left out silently.

## Names

| Now | Proposed | Result |
|---|---|---|
| `read` | `read_elements` | One row per element |
| | `read_attributes` | One row per file |

`read` is renamed because it no longer says which of the two you get. This is a breaking
change, and free to make before the first release. Rust gets `AttributeReader` next to
`ElementReader`, and C gets `arrow_dicom_read_attributes`.

## How it is built

- In the Rust core, directly on the parser's events. It does not build the element table
  first, because building those rows takes most of the time there.
- Conversion is a module of its own, without Arrow, so that it can be tested by itself.
- The number of values per attribute is not in the dictionary we use (dicom-rs 0.10.1). We
  add a table with the attributes that can have more than one, about 500 of 5091. A test
  compares all of it with pydicom's dictionary.

## What was tried

A throwaway prototype of these rules ran on the 192 sample files in pydicom, asking for 13
attributes. All 1178 values it returned were equal to pydicom's. 13 files were refused, as
they are now.

It found 28 values that it could not convert: 14 names and IDs in character sets that we do
not support yet ([#7](https://github.com/obin1000/arrow-dicom/issues/7)), and 14 attributes
stored as `UN` in 2 files ([#17](https://github.com/obin1000/arrow-dicom/issues/17)). Those
two issues will make this table more complete.

## Left for later

- All items of a sequence as a list, such as `Sequence[*].Keyword`. Multi-frame images need it
- Private attributes, which need a creator name and a type from the user
- Dates with times and time zones, and the parts of a person's name
- Typed columns in the element table. This table covers most of the need

## Steps

1. Conversion module and the table of value counts, with tests against pydicom
2. `AttributeReader` in Rust
3. C, C++ and Python, the rename, and the documentation
