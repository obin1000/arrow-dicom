# arrow-dicom: read DICOM files into Apache Arrow

[![CI](https://github.com/obin1000/arrow-dicom/actions/workflows/ci.yml/badge.svg)](https://github.com/obin1000/arrow-dicom/actions/workflows/ci.yml)

**arrow-dicom** is a DICOM reader for **Python, Rust, C and C++** that turns
medical imaging files into [Apache Arrow](https://arrow.apache.org) tables. Load
DICOM metadata straight into **Polars, pandas, DuckDB or PyArrow**, or save it as
**Parquet**, without writing a loop over tags.

- **One row per data element**, including nested sequences and private tags. The
  schema is the same for every file.
- **Strict by default.** A damaged file gives an error with a byte position,
  never wrong or partial data. An opt-in [tolerant mode](#files-that-break-the-standard)
  records every deviation it accepts.
- **Nothing is hidden.** Every row keeps the original bytes. Text that cannot be
  decoded exactly is marked, not guessed.
- **Memory-safe core** in Rust without `unsafe` code, checked element by element
  against [pydicom](https://pydicom.github.io).

> **Status: early.** It does not decode pixels or provide typed number and date
> columns yet. It has not been validated for clinical use. The output contains
> patient data, as the input does: nothing is de-identified.

## Quick start

### Python

Needs Python 3.11 or later and a [Rust toolchain](https://rustup.rs), because the
package is not on PyPI yet:

```sh
pip install "git+https://github.com/obin1000/arrow-dicom#subdirectory=crates/arrow-dicom-python"
pip install polars
```

```python
import arrow_dicom
import polars as pl

df = pl.DataFrame(arrow_dicom.read(["a.dcm", "b.dcm"]))
print(df.filter(pl.col("keyword") == "PatientName").select("file", "text"))
```

### Rust

```sh
cargo add arrow-dicom --git https://github.com/obin1000/arrow-dicom
```

```rust,no_run
use arrow_dicom::{ReadOptions, read_file};

fn main() -> Result<(), arrow_dicom::Error> {
    for batch in read_file("a.dcm", ReadOptions::default())? {
        println!("{} data elements", batch.num_rows());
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
  arrow_dicom::ElementReader reader({"a.dcm", "b.dcm"});
  while (auto batch = reader.next())
    std::cout << (*batch)->length << " data elements\n";
}
```

`reader.stream()` gives an `ArrowArrayStream` for any Arrow implementation. From
C, call `arrow_dicom_read_files` in
[`arrow_dicom.h`](crates/arrow-dicom-capi/include/arrow_dicom.h).

## What you get

| path | keyword | vr | text |
|---|---|---|---|
| `00080060` | Modality | CS | CT |
| `00081140` | ReferencedImageSequence | SQ | |
| `00081140[0].00081155` | ReferencedSOPInstanceUID | UI | 1.2.3 |
| `00100010` | PatientName | PN | Doe^Jane |

Each row also has `file`, `offset`, `depth`, `tag`, `length`, `value` (the bytes),
`text_status` and `deviations`. All columns are described in
[ARCHITECTURE.md](docs/ARCHITECTURE.md#schema).

## Recipes

Convert DICOM metadata to Parquet:

```python
import arrow_dicom
import pyarrow as pa
import pyarrow.parquet as pq

pq.write_table(pa.table(arrow_dicom.read(["a.dcm", "b.dcm"])), "metadata.parquet")
```

Get a pandas DataFrame:

```python
import arrow_dicom
import pyarrow as pa

df = pa.table(arrow_dicom.read("a.dcm")).to_pandas()
```

One row per file, with a column per attribute:

```python
import arrow_dicom
import polars as pl

wide = (
    pl.DataFrame(arrow_dicom.read(["a.dcm", "b.dcm"]))
    .filter(pl.col("depth") == 0, pl.col("keyword").is_in(["PatientID", "Modality"]))
    .pivot("keyword", index="file", values="text")
)
```

Query DICOM files with SQL in DuckDB:

```python
import arrow_dicom
import duckdb
import pyarrow as pa

elements = pa.table(arrow_dicom.read(["a.dcm", "b.dcm"]))
print(duckdb.sql("SELECT file, text FROM elements WHERE keyword = 'Modality'"))
```

Read a numeric value. `value` is always little endian:

```python
import struct

import arrow_dicom
import polars as pl

df = pl.DataFrame(arrow_dicom.read("a.dcm"))
rows = df.filter(pl.col("keyword") == "Rows")["value"][0]
print(struct.unpack("<H", rows)[0])
```

Pixel data is listed but not copied unless you pass `include_pixel_data=True`.

## Files that break the standard

They are refused, with the reason and the position in the file:

```python
import arrow_dicom
import pyarrow as pa

try:
    pa.table(arrow_dicom.read("odd.dcm"))
except Exception as error:
    print(error)  # odd.dcm: at byte ...: element (0010,0010) has invalid length 3
```

Tolerant mode accepts a fixed set of deviations instead, such as odd lengths and
duplicate tags, and records each one in the `deviations` column:

```python
import arrow_dicom
import polars as pl

df = pl.DataFrame(arrow_dicom.read("odd.dcm", tolerant=True))
print(df.filter(pl.col("deviations").is_not_null()).select("path", "deviations"))
```

In Rust use `ReadOptions::default().with_tolerant(true)`, in C the flag
`ARROW_DICOM_TOLERANT`, and in C++ `ReadOptions::tolerant`. The accepted
deviations are listed in [ARCHITECTURE.md](docs/ARCHITECTURE.md#tolerant-mode).
Truncated files are refused in both modes.

## Should I use this or pydicom?

Use [pydicom](https://pydicom.github.io) to edit or write DICOM, to decode pixels,
or for anything that needs a mature library. Use arrow-dicom to get the metadata of
files into a table, or for the same reader in several languages.
[LANDSCAPE.md](docs/LANDSCAPE.md) compares more projects.

## Limits

arrow-dicom does not support the whole DICOM standard.
[CONFORMANCE.md](docs/CONFORMANCE.md) lists what is supported, what is refused and
what is not checked. The most important limits:

- Compressed images are returned as stored fragments. A fragment is not always a
  whole frame.
- Missing or contradictory attributes are not reported.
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
