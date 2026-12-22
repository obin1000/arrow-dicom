# arrow-dicom: read DICOM files into Apache Arrow

[![CI](https://github.com/obin1000/arrow-dicom/actions/workflows/ci.yml/badge.svg)](https://github.com/obin1000/arrow-dicom/actions/workflows/ci.yml)

**arrow-dicom** is a DICOM reader for **Python, Rust, C and C++** that turns
medical imaging files into [Apache Arrow](https://arrow.apache.org) tables. Load
DICOM metadata straight into **pandas, Polars, DuckDB or PyArrow**, or save it as
**Parquet**, without writing a loop over tags.

- **One row per file**, with a typed column for each attribute you ask for: numbers,
  dates and times instead of text.
- **Or one row per data element**, with everything in the file, including nested
  sequences and private tags.
- **Strict by default.** A damaged file gives an error with a byte position,
  never wrong or partial data. An opt-in [tolerant mode](#files-that-break-the-standard)
  records every deviation it accepts.
- **Nothing is guessed.** A value that cannot be converted exactly is null, with the
  reason next to it. The original bytes stay available.
- **Memory-safe core** in Rust without `unsafe` code, checked element by element
  against [pydicom](https://pydicom.github.io).

> **Status: early.** It does not decode pixels. It has not been validated for clinical
> use. The output contains patient data, as the input does: nothing is de-identified.

## Quick start

### Python

Needs Python 3.11 or later and a [Rust toolchain](https://rustup.rs), because the
package is not on PyPI yet:

```sh
pip install "git+https://github.com/obin1000/arrow-dicom#subdirectory=crates/arrow-dicom-python"
pip install pandas pyarrow
```

```python
import arrow_dicom
import pyarrow as pa

columns = ["PatientName", "StudyDate", "Rows", "PixelSpacing"]
df = pa.table(arrow_dicom.read_attributes(["a.dcm", "b.dcm"], columns)).to_pandas()
print(df)
```

### Rust

```sh
cargo add arrow-dicom --git https://github.com/obin1000/arrow-dicom
```

```rust,no_run
use arrow_dicom::{AttributeOptions, AttributeReader, Column};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let columns = vec![Column::new("PatientName")?, Column::new("Rows")?];
    let paths = ["a.dcm".into(), "b.dcm".into()];
    for batch in AttributeReader::new(paths, columns, AttributeOptions::default())? {
        println!("{} files", batch?.num_rows());
    }
    Ok(())
}
```

### C and C++

```cmake
include(FetchContent)
FetchContent_Declare(arrow_dicom
  GIT_REPOSITORY https://github.com/obin1000/arrow-dicom
  GIT_TAG main
  SOURCE_SUBDIR crates/arrow-dicom-capi)
FetchContent_MakeAvailable(arrow_dicom)
target_link_libraries(my_program PRIVATE arrow_dicom::arrow_dicom)
```

```cpp
#include <arrow_dicom.hpp>
#include <iostream>

int main() {
  arrow_dicom::AttributeReader reader({"a.dcm", "b.dcm"}, {"PatientName", "Rows"});
  while (auto batch = reader.next())
    std::cout << (*batch)->length << " files\n";
}
```

`reader.stream()` gives an `ArrowArrayStream` for any Arrow implementation. From
C, call `arrow_dicom_read_attributes` in
[`arrow_dicom.h`](crates/arrow-dicom-capi/include/arrow_dicom.h).

## Example: from DICOM to Arrow

A small, made-up DICOM file, as pydicom prints it:

```text
(0008,0005) Specific Character Set              CS: 'ISO_IR 100'
(0008,0060) Modality                            CS: 'CT'
(0008,1140)  Referenced Image Sequence  1 item(s) ----
   (0008,1155) Referenced SOP Instance UID         UI: 1.2.3
   ---------
(0010,0010) Patient's Name                      PN: 'Doe^Zoë'
(0028,0010) Rows                                US: 512
```

### One row per file

`arrow_dicom.read_attributes("example.dcm", ["PatientName", "Modality", "Rows", "StudyDate"])`
gives:

| file | PatientName | Modality | Rows | StudyDate | issues | error |
| --- | --- | --- | --- | --- | --- | --- |
| example.dcm | Doe^Zoë | CT | 512 | *null* | *null* | *null* |

- **Types** come from the DICOM dictionary, so they are the same for every file: here
  text, uint16 for Rows, and a date.
- **`issues`** says which values could not be converted, and why. A null without an
  issue, such as this study date, means that the attribute is absent or empty.
- **`error`** is only used with `errors="report"`, see [below](#files-that-break-the-standard).
- Inside a sequence, say which item:
  `"ReferencedImageSequence[0].ReferencedSOPInstanceUID"`.

### One row per data element

`arrow_dicom.read_elements("example.dcm")` gives everything in the file:

| offset | path | depth | tag | vr | keyword | length | value | text | text_status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 172 | `00080005` | 0 | `0x00080005` | CS | SpecificCharacterSet | 10 | `49 53 4F 5F 49 52 20 31 30 30` | ISO_IR 100 | ok |
| 190 | `00080060` | 0 | `0x00080060` | CS | Modality | 2 | `43 54` | CT | ok |
| 200 | `00081140` | 0 | `0x00081140` | SQ | ReferencedImageSequence | 22 | *null* | *null* | *null* |
| 220 | `00081140[0].00081155` | 1 | `0x00081155` | UI | ReferencedSOPInstanceUID | 6 | `31 2E 32 2E 33 00` | 1.2.3 | ok |
| 234 | `00100010` | 0 | `0x00100010` | PN | PatientName | 8 | `44 6F 65 5E 5A 6F EB 20` | Doe^Zoë | ok |
| 250 | `00280010` | 0 | `0x00280010` | US | Rows | 2 | `00 02` | *null* | *null* |

- **Nested elements** are ordinary rows. `path` says where they are: this one is in
  the first item, `[0]`, of the sequence `00081140`.
- **`value`** has the bytes as stored, including padding. **`text`** has the decoded
  text without it, here from Latin-1. Numbers such as Rows have no text: `00 02` is
  512 in little endian.
- **Two columns are left out here.** `file` is `example.dcm` in every row. `deviations`
  is null, because nothing is wrong with this file.
- The rows of the file meta group (`0002xxxx`) come first, and are left out too.

`tag` is an integer, shown here in hexadecimal. Both tables are described in
[ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Recipes

Save all DICOM metadata as Parquet:

```python
import arrow_dicom
import pyarrow as pa
import pyarrow.parquet as pq

pq.write_table(pa.table(arrow_dicom.read_elements(["a.dcm", "b.dcm"])), "metadata.parquet")
```

Get a Polars DataFrame, which needs no PyArrow:

```python
import arrow_dicom
import polars as pl

df = pl.DataFrame(arrow_dicom.read_attributes(["a.dcm", "b.dcm"], ["PatientName", "Rows"]))
print(df)
```

Choose the names of the columns:

```python
import arrow_dicom
import polars as pl

columns = {"patient": "PatientID", "image": "SOPInstanceUID", "height": "Rows"}
print(pl.DataFrame(arrow_dicom.read_attributes("a.dcm", columns)))
```

Query DICOM files with SQL in DuckDB:

```python
import arrow_dicom
import duckdb
import pyarrow as pa

files = pa.table(arrow_dicom.read_attributes(["a.dcm", "b.dcm"], ["PatientID", "Rows"]))
print(duckdb.sql('SELECT PatientID, count(*) FROM files WHERE "Rows" >= 512 GROUP BY ALL'))
```

Find an attribute wherever it is, also inside sequences:

```python
import arrow_dicom
import polars as pl

df = pl.DataFrame(arrow_dicom.read_elements("a.dcm"))
print(df.filter(pl.col("keyword") == "PatientName").select("path", "text"))
```

In the element table, pixel data is listed but not copied unless you pass
`include_pixel_data=True`.

## Files that break the standard

They are refused, with the reason and the position in the file:

```python
import arrow_dicom
import pyarrow as pa

try:
    pa.table(arrow_dicom.read_elements("odd.dcm"))
except Exception as error:
    print(error)  # odd.dcm: at byte ...: element (0010,0010) has invalid length 3
```

To go through a large archive, give those files a row with the reason instead:

```python
import arrow_dicom
import polars as pl

stream = arrow_dicom.read_attributes(["a.dcm", "odd.dcm"], ["PatientID"], errors="report")
df = pl.DataFrame(stream)
print(df.filter(pl.col("error").is_not_null()).select("file", "error"))
```

Tolerant mode accepts a fixed set of deviations, such as odd lengths and duplicate
tags. The element table records each one in the `deviations` column:

```python
import arrow_dicom
import polars as pl

df = pl.DataFrame(arrow_dicom.read_elements("odd.dcm", tolerant=True))
print(df.filter(pl.col("deviations").is_not_null()).select("path", "deviations"))
```

`read_attributes` has `tolerant=True` too, and lists them in `issues`. An attribute that
occurs twice is null there, because there is no telling which value is right. Rust, C
and C++ have the same options. The accepted
deviations are listed in [ARCHITECTURE.md](docs/ARCHITECTURE.md#tolerant-mode).
Truncated files are refused in both modes.

## Should I use this or pydicom?

Use [pydicom](https://pydicom.github.io) to edit or write DICOM, to decode pixels,
or for anything that needs a mature library. Use arrow-dicom to get the metadata of
files into a table, or for the same reader in several languages.
[LANDSCAPE.md](docs/LANDSCAPE.md) compares more projects.

## Limits

- Text in ASCII, Latin-1 and UTF-8 is decoded. For other character sets, only
  plain ASCII values are.
- Deflated transfer syntaxes are refused.
- If it becomes part of a medical device, it and its dependencies must go through
  that device's own process, for example as SOUP under IEC 62304.

## Using it with AI assistants

[`llms.txt`](llms.txt) describes the whole API in one short file. Give it to an
AI assistant that writes code *using* this library. [`AGENTS.md`](AGENTS.md) is for
coding agents that work *on* it. The Python examples in both this file and
`llms.txt` are run by the tests.

## Development

| Path | Contents |
|---|---|
| `crates/arrow-dicom` | The reader |
| `crates/arrow-dicom-capi` | C header, C++ header, and a CMake project |
| `crates/arrow-dicom-python` | Python package, built with maturin |
| `fuzz` | Fuzz target for `cargo fuzz` |
| `docs` | [Design](docs/ARCHITECTURE.md) and [related projects](docs/LANDSCAPE.md) |

```sh
# Rust
cargo test
cargo clippy --workspace --all-targets -- -D warnings
cargo bench -p arrow-dicom

# C and C++
cmake -S crates/arrow-dicom-capi -B build
cmake --build build --config Release
ctest --test-dir build -C Release

# Python
cd crates/arrow-dicom-python
uv run pytest

# Fuzzing, with a nightly toolchain and cargo install cargo-fuzz
cargo +nightly fuzz run read
```

On Windows, keep the repository in a short path. The linker fails with `LNK1104`
when build paths exceed 260 characters.

## Licence

No licence has been chosen yet, so no permission to reuse the code is given.
